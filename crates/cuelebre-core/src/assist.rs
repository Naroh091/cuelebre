// SPDX-License-Identifier: GPL-3.0-only

//! Lo que la IA necesita del almacén: el correo en limpio para leerlo, dónde
//! guardar lo que calcula para no pedirlo dos veces, y la cuenta de lo gastado.
//!
//! Aquí no se habla con ningún modelo; eso lo hace `cuelebre-ai`.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::store::{Result, Store};
use crate::{Address, clean};

/// Un mensaje preparado para que lo lea un modelo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reading {
    pub message_id: i64,
    pub folder_id: i64,
    pub from: Vec<Address>,
    pub to: Vec<Address>,
    pub date: Option<i64>,
    pub subject: String,
    /// Lo que el autor escribió, sin citas, firma ni avisos legales.
    pub text: String,
    /// Nombres de los adjuntos que no van dentro del texto.
    pub attachments: Vec<String>,
}

/// Tokens gastados en una petición.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Spent {
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    /// En millonésimas de dólar, si se conoce el precio del modelo.
    pub cost_micros: Option<i64>,
}

/// Gasto acumulado de una función con un modelo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRow {
    pub feature: String,
    pub endpoint: String,
    pub model: String,
    pub requests: u64,
    pub input: u64,
    pub output: u64,
    /// `None` si alguna de las peticiones no tiene precio conocido.
    pub cost_micros: Option<i64>,
}

/// Un resumen guardado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub text: String,
    pub model: String,
    pub created_at: i64,
    /// Falso si desde que se hizo han llegado mensajes al hilo.
    pub current: bool,
}

/// Qué clase de correo es.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Alguien espera una respuesta del usuario.
    NeedsReply,
    /// Para estar al tanto; no pide nada.
    Informative,
    Newsletter,
    /// Avisos automáticos de servicios y programas.
    Notification,
    /// Facturas, recibos y pagos.
    Invoice,
}

impl Category {
    pub const ALL: [Self; 5] = [
        Self::NeedsReply,
        Self::Informative,
        Self::Newsletter,
        Self::Notification,
        Self::Invoice,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::NeedsReply => "needs_reply",
            Self::Informative => "informative",
            Self::Newsletter => "newsletter",
            Self::Notification => "notification",
            Self::Invoice => "invoice",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.as_str() == value)
    }
}

/// Lo que se ha sacado de un hilo al clasificarlo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Triage {
    pub category: Category,
    /// De 1 (puede esperar) a 3 (cuanto antes).
    pub priority: u8,
    /// De qué va, en una línea.
    #[serde(default)]
    pub gist: String,
    /// Lo que se le pide al usuario que haga.
    #[serde(default)]
    pub tasks: Vec<String>,
    /// Fecha límite, como `AAAA-MM-DD`, si el correo menciona alguna.
    #[serde(default)]
    pub due: Option<String>,
    /// Datos sueltos que conviene tener a mano: importe, número de pedido…
    #[serde(default)]
    pub facts: Vec<Fact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub label: String,
    pub value: String,
}

impl Store {
    /// Cuenta a la que pertenece un hilo.
    pub fn thread_account(&self, thread_id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT account_id FROM thread WHERE id = ?1",
                [thread_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Hilo al que pertenece un mensaje.
    pub fn message_thread(&self, message_pk: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT thread_id FROM message WHERE id = ?1",
                [message_pk],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Huella de un hilo: cambia cuando entra o sale algún mensaje.
    pub fn thread_fingerprint(&self, thread_id: i64) -> Result<String> {
        Ok(self.conn.query_row(
            "SELECT count(DISTINCT stable_id) || ':' || coalesce(max(id), 0)
             FROM message WHERE thread_id = ?1",
            [thread_id],
            |row| row.get(0),
        )?)
    }

    /// Los mensajes de un hilo en limpio, del más antiguo al más reciente.
    /// Cada texto se corta a `max_chars` caracteres.
    pub fn thread_reading(&self, thread_id: i64, max_chars: usize) -> Result<Vec<Reading>> {
        let details = self.thread_details(thread_id, None)?;
        Ok(details
            .into_iter()
            .filter(|detail| !detail.summary.flags.draft)
            .enumerate()
            .map(|(position, detail)| {
                let full = clean::readable(detail.text.as_deref(), detail.html.as_deref());
                let own = clean::own_words(&full);
                // Un mensaje que es todo cita (un reenvío, por ejemplo) se lee entero. Y el
                // primero que tenemos también: lo que cita son mensajes que no están aquí (nos
                // añadieron a mitad de conversación, o son de antes de la primera
                // sincronización), y sin ellos el modelo solo vería el final del hilo.
                let text = if position == 0 || own.trim().is_empty() {
                    full.trim().to_owned()
                } else {
                    own
                };
                Reading {
                    message_id: detail.summary.id,
                    folder_id: detail.summary.folder_id,
                    from: detail.summary.from,
                    to: detail.to,
                    date: detail.summary.date,
                    subject: detail.summary.subject,
                    text: clean::truncate(&text, max_chars).to_owned(),
                    attachments: detail
                        .attachments
                        .into_iter()
                        .filter(|attachment| !attachment.inline)
                        .filter_map(|attachment| attachment.filename)
                        .collect(),
                }
            })
            .collect())
    }

    /// Apunta lo gastado en una petición.
    pub fn record_usage(
        &self,
        feature: &str,
        endpoint: &str,
        model: &str,
        spent: Spent,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO ai_usage (feature, endpoint, model, input, output, cached, cost_micros)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                feature,
                endpoint,
                model,
                spent.input as i64,
                spent.output as i64,
                spent.cached as i64,
                spent.cost_micros
            ],
        )?;
        Ok(())
    }

    /// Gasto desde un momento dado, por función y modelo, de mayor a menor.
    pub fn usage_since(&self, since: i64) -> Result<Vec<UsageRow>> {
        let mut statement = self.conn.prepare(
            "SELECT feature, endpoint, model, count(*), sum(input), sum(output),
                    sum(cost_micros), count(cost_micros)
             FROM ai_usage WHERE at >= ?1
             GROUP BY feature, endpoint, model
             ORDER BY sum(input) + sum(output) DESC",
        )?;
        let rows = statement.query_map([since], |row| {
            let requests: i64 = row.get(3)?;
            let priced: i64 = row.get(7)?;
            Ok(UsageRow {
                feature: row.get(0)?,
                endpoint: row.get(1)?,
                model: row.get(2)?,
                requests: requests as u64,
                input: row.get::<_, i64>(4)? as u64,
                output: row.get::<_, i64>(5)? as u64,
                cost_micros: if priced == requests {
                    row.get(6)?
                } else {
                    None
                },
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Cuándo empezó el mes en curso, en hora local.
    pub fn month_start(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT unixepoch('now', 'localtime', 'start of month', 'utc')",
            [],
            |row| row.get(0),
        )?)
    }

    /// Lo gastado este mes con precio conocido, en millonésimas de dólar.
    pub fn spent_this_month(&self) -> Result<i64> {
        let since = self.month_start()?;
        Ok(self.conn.query_row(
            "SELECT coalesce(sum(cost_micros), 0) FROM ai_usage WHERE at >= ?1",
            [since],
            |row| row.get(0),
        )?)
    }

    /// El resumen guardado de un hilo, valga todavía o no.
    pub fn summary(&self, thread_id: i64) -> Result<Option<Summary>> {
        let fingerprint = self.thread_fingerprint(thread_id)?;
        Ok(self
            .conn
            .query_row(
                "SELECT text, model, created_at, fingerprint FROM ai_summary WHERE thread_id = ?1",
                [thread_id],
                |row| {
                    Ok(Summary {
                        text: row.get(0)?,
                        model: row.get(1)?,
                        created_at: row.get(2)?,
                        current: row.get::<_, String>(3)? == fingerprint,
                    })
                },
            )
            .optional()?)
    }

    /// Guarda el resumen de un hilo tal como está ahora.
    pub fn save_summary(
        &self,
        thread_id: i64,
        fingerprint: &str,
        model: &str,
        text: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO ai_summary (thread_id, fingerprint, model, text) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (thread_id) DO UPDATE SET fingerprint = excluded.fingerprint,
                 model = excluded.model, text = excluded.text, created_at = unixepoch()",
            params![thread_id, fingerprint, model, text],
        )?;
        Ok(())
    }

    /// Guarda la clasificación de un hilo tal como está ahora.
    pub fn save_triage(&self, thread_id: i64, fingerprint: &str, triage: &Triage) -> Result<()> {
        self.conn.execute(
            "INSERT INTO ai_triage (thread_id, fingerprint, category, priority, needs_reply, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (thread_id) DO UPDATE SET fingerprint = excluded.fingerprint,
                 category = excluded.category, priority = excluded.priority,
                 needs_reply = excluded.needs_reply, data = excluded.data,
                 created_at = unixepoch()",
            params![
                thread_id,
                fingerprint,
                triage.category.as_str(),
                triage.priority,
                triage.category == Category::NeedsReply,
                serde_json::to_string(triage)?
            ],
        )?;
        Ok(())
    }

    /// Clasificación de los hilos indicados que la tengan.
    pub fn triage_of(&self, thread_ids: &[i64]) -> Result<Vec<(i64, Triage)>> {
        let mut statement = self
            .conn
            .prepare("SELECT data FROM ai_triage WHERE thread_id = ?1")?;
        let mut found = Vec::new();
        for id in thread_ids {
            let data: Option<String> = statement.query_row([id], |row| row.get(0)).optional()?;
            if let Some(triage) = data.and_then(|data| serde_json::from_str(&data).ok()) {
                found.push((*id, triage));
            }
        }
        Ok(found)
    }

    /// Hilos de la bandeja de entrada con actividad desde `since` que no están
    /// clasificados o han cambiado desde que se clasificaron. Los más
    /// recientes primero.
    pub fn threads_to_triage(&self, account_id: &str, since: i64, limit: u32) -> Result<Vec<i64>> {
        let mut statement = self.conn.prepare(
            "SELECT t.id FROM thread t
             WHERE t.account_id = ?1 AND coalesce(t.last_date, 0) >= ?2
               AND EXISTS (SELECT 1 FROM message m JOIN folder f ON f.id = m.folder_id
                           WHERE m.thread_id = t.id AND f.role = 'inbox')
               AND NOT EXISTS (
                   SELECT 1 FROM ai_triage a WHERE a.thread_id = t.id
                     AND a.fingerprint = (SELECT count(DISTINCT stable_id) || ':' || coalesce(max(id), 0)
                                          FROM message WHERE thread_id = t.id))
             ORDER BY t.last_date DESC LIMIT ?3",
        )?;
        let rows = statement.query_map(params![account_id, since, limit], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Textos recientes que el usuario ha enviado, para imitar su manera de
    /// escribir. Solo lo suyo: sin citas ni firma.
    pub fn sent_samples(
        &self,
        account_id: &str,
        limit: u32,
        max_chars: usize,
    ) -> Result<Vec<String>> {
        let mut statement = self.conn.prepare(
            "SELECT b.text, b.html FROM message m
             JOIN folder f ON f.id = m.folder_id
             JOIN message_body b ON b.message_pk = m.id
             WHERE m.account_id = ?1 AND f.role = 'sent'
             ORDER BY m.date DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![account_id, limit * 3], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
            ))
        })?;
        let mut samples = Vec::new();
        for row in rows {
            let (text, html) = row?;
            let own = clean::own_words(&clean::readable(text.as_deref(), html.as_deref()));
            // Los muy cortos no enseñan nada del estilo.
            if own.chars().count() >= 80 {
                samples.push(clean::truncate(&own, max_chars).to_owned());
            }
            if samples.len() as u32 >= limit {
                break;
            }
        }
        Ok(samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::RemoteState;
    use crate::{FolderRole, mime};

    const A: &str = "a";

    fn store() -> (Store, i64, i64) {
        let store = Store::open_in_memory().unwrap();
        store.upsert_account(A, "ana@cuelebre.test", "Ana").unwrap();
        let inbox = store
            .upsert_folder(A, "INBOX", Some("/"), Some(FolderRole::Inbox), true)
            .unwrap();
        let sent = store
            .upsert_folder(A, "Enviados", Some("/"), Some(FolderRole::Sent), true)
            .unwrap();
        (store, inbox, sent)
    }

    fn add(store: &mut Store, folder: i64, uid: u32, id: &str, reply_to: Option<&str>, body: &str) {
        let thread = reply_to.map_or(String::new(), |parent| {
            format!("In-Reply-To: <{parent}@x>\r\nReferences: <{parent}@x>\r\n")
        });
        let raw = format!(
            "From: Luis <luis@proveedor.example>\r\nTo: ana@cuelebre.test\r\nSubject: Plazos\r\n\
             Date: Mon, 02 Mar 2026 10:00:00 +0000\r\nMessage-ID: <{id}@x>\r\n{thread}\r\n{body}\r\n"
        );
        let parsed = mime::parse(A, raw.as_bytes()).unwrap();
        let state = RemoteState {
            uid,
            size: 100,
            ..RemoteState::default()
        };
        store
            .upsert_message(A, folder, &state, &parsed, true)
            .unwrap();
    }

    fn only_thread(store: &Store) -> i64 {
        store.threads(A, None, 10, 0).unwrap()[0].id
    }

    #[test]
    fn a_thread_is_read_without_quotes_and_a_summary_ages_with_it() {
        let (mut store, inbox, _) = store();
        add(&mut store, inbox, 1, "m1", None, "¿Os va bien el día 12?");
        let thread = only_thread(&store);
        assert_eq!(store.thread_account(thread).unwrap().as_deref(), Some(A));
        assert_eq!(store.summary(thread).unwrap(), None);

        let before = store.thread_fingerprint(thread).unwrap();
        store
            .save_summary(thread, &before, "modelo", "Piden fecha.")
            .unwrap();
        let saved = store.summary(thread).unwrap().unwrap();
        assert_eq!(
            (saved.text.as_str(), saved.model.as_str(), saved.current),
            ("Piden fecha.", "modelo", true)
        );

        add(
            &mut store,
            inbox,
            2,
            "m2",
            Some("m1"),
            "Sí, perfecto.\n\n> ¿Os va bien el día 12?",
        );
        let reading = store.thread_reading(thread, 1000).unwrap();
        assert_eq!(reading.len(), 2);
        assert_eq!(reading[1].text, "Sí, perfecto.");
        assert_eq!(reading[1].from[0].email, "luis@proveedor.example");
        assert_eq!(
            store.thread_reading(thread, 4).unwrap()[0]
                .text
                .chars()
                .count(),
            4
        );
        // El primer mensaje que tenemos conserva lo que cita: es la parte del hilo que falta.
        let mut late = Store::open_in_memory().unwrap();
        late.upsert_account(A, "ana@cuelebre.test", "Ana").unwrap();
        let late_inbox = late
            .upsert_folder(A, "INBOX", Some("/"), Some(FolderRole::Inbox), true)
            .unwrap();
        add(
            &mut late,
            late_inbox,
            1,
            "m9",
            Some("perdido"),
            "Te añado al hilo.\n\n> Quedamos en entregar el día 20.",
        );
        let text = &late.thread_reading(only_thread(&late), 1000).unwrap()[0].text;
        assert!(text.contains("Te añado al hilo.") && text.contains("entregar el día 20"));
        // Con un mensaje más, el resumen sigue ahí pero ya no está al día.
        assert_ne!(store.thread_fingerprint(thread).unwrap(), before);
        assert!(!store.summary(thread).unwrap().unwrap().current);
    }

    #[test]
    fn only_new_or_changed_inbox_threads_wait_to_be_sorted() {
        let (mut store, inbox, sent) = store();
        add(&mut store, inbox, 1, "m1", None, "Factura adjunta");
        add(
            &mut store,
            sent,
            1,
            "s1",
            None,
            "Algo que envié yo, que no está en la bandeja",
        );
        let thread = store
            .threads(A, Some(inbox), 10, 0)
            .unwrap()
            .first()
            .unwrap()
            .id;
        assert_eq!(store.threads_to_triage(A, 0, 10).unwrap(), [thread]);
        // Lo viejo no se clasifica.
        assert!(
            store
                .threads_to_triage(A, 4_000_000_000, 10)
                .unwrap()
                .is_empty()
        );

        let triage = Triage {
            category: Category::Invoice,
            priority: 2,
            gist: "Factura de marzo".into(),
            tasks: vec!["Pagar".into()],
            due: Some("2026-03-31".into()),
            facts: vec![Fact {
                label: "Importe".into(),
                value: "48,40 €".into(),
            }],
        };
        let fingerprint = store.thread_fingerprint(thread).unwrap();
        store.save_triage(thread, &fingerprint, &triage).unwrap();
        assert!(store.threads_to_triage(A, 0, 10).unwrap().is_empty());
        assert_eq!(store.triage_of(&[thread, 999]).unwrap(), [(thread, triage)]);
        // Una respuesta nueva lo devuelve a la cola.
        add(&mut store, inbox, 2, "m2", Some("m1"), "Corrijo el importe");
        assert_eq!(store.threads_to_triage(A, 0, 10).unwrap(), [thread]);
    }

    #[test]
    fn spending_adds_up_by_feature_and_model() {
        let (store, ..) = store();
        let spent = |cost| Spent {
            input: 1000,
            output: 100,
            cached: 0,
            cost_micros: cost,
        };
        store
            .record_usage("summary", "ia1", "grande", spent(Some(700)))
            .unwrap();
        store
            .record_usage("summary", "ia1", "grande", spent(Some(300)))
            .unwrap();
        store
            .record_usage("triage", "ia2", "local", spent(None))
            .unwrap();
        let rows = store.usage_since(store.month_start().unwrap()).unwrap();
        assert_eq!(rows.len(), 2);
        let summary = rows.iter().find(|row| row.feature == "summary").unwrap();
        assert_eq!(
            (summary.requests, summary.input, summary.cost_micros),
            (2, 2000, Some(1000))
        );
        let local = rows.iter().find(|row| row.feature == "triage").unwrap();
        assert_eq!(local.cost_micros, None);
        assert_eq!(store.spent_this_month().unwrap(), 1000);
        assert!(store.usage_since(4_000_000_000).unwrap().is_empty());
    }

    #[test]
    fn style_samples_come_from_sent_mail_and_carry_no_quotes() {
        let (mut store, inbox, sent) = store();
        let long = "Hola, Luis: te confirmo que el día 12 nos viene bien para la entrega; avísame la víspera y lo organizamos.";
        add(
            &mut store,
            sent,
            1,
            "s1",
            None,
            &format!("{long}\n\n> ¿Os va bien el día 12?"),
        );
        add(&mut store, sent, 2, "s2", None, "Vale.");
        add(&mut store, inbox, 1, "m1", None, &long.repeat(2));
        assert_eq!(store.sent_samples(A, 4, 500).unwrap(), [long]);
    }
}
