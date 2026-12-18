// SPDX-License-Identifier: GPL-3.0-only

//! Búsqueda por significado.
//!
//! Cada mensaje se parte en pasajes y de cada uno se guarda un vector que
//! calcula un modelo elegido por el usuario (ADR 0004). Buscar es comparar el
//! vector de la consulta con todos los de la cuenta, y lo que sale se funde
//! con la búsqueda por palabras de siempre.
//!
//! Aquí no se habla con ningún modelo: quien llama trae los vectores hechos.

use rusqlite::types::Value;
use rusqlite::{OptionalExtension, params};

use crate::clean;
use crate::query::{self, Expr};
use crate::store::{Found, Result, Store};

/// Caracteres de cada pasaje y cuánto se pisa con el siguiente.
const PASSAGE_CHARS: usize = 1200;
const PASSAGE_OVERLAP: usize = 150;
/// Pasajes por mensaje como mucho: lo que sigue rara vez es del autor.
const MAX_PASSAGES: usize = 8;
/// Lo que se parece menos que esto a lo mejor encontrado no se enseña.
const NEAR_ENOUGH: f32 = 0.8;
/// Constante de la fusión de listas (RRF); 60 es la del artículo original.
const RRF_K: f32 = 60.0;

/// Un mensaje al que le faltan los vectores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub stable_id: String,
    pub message_pk: i64,
    /// Para que quien indexa aplique las exclusiones del usuario.
    pub folder_path: String,
    pub from: Vec<String>,
}

/// Cuánto de una cuenta está indexado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

/// Deja un vector con longitud uno y lo pasa a bytes. Así comparar dos es
/// solo multiplicar y sumar.
fn pack(vector: &[f32]) -> Vec<u8> {
    let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    let scale = if norm > 0.0 { 1.0 / norm } else { 0.0 };
    vector
        .iter()
        .flat_map(|x| (x * scale).to_le_bytes())
        .collect()
}

fn unit(vector: &[f32]) -> Vec<f32> {
    let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    let scale = if norm > 0.0 { 1.0 / norm } else { 0.0 };
    vector.iter().map(|x| x * scale).collect()
}

/// Parecido entre un vector de longitud uno y otro guardado.
fn likeness(query: &[f32], stored: &[u8]) -> Option<f32> {
    if stored.len() != query.len() * 4 {
        return None;
    }
    Some(
        stored
            .as_chunks::<4>()
            .0
            .iter()
            .zip(query)
            .map(|(bytes, q)| f32::from_le_bytes(*bytes) * q)
            .sum(),
    )
}

/// Mensajes que cuentan para el índice: ni borradores, ni papelera, ni correo
/// no deseado.
const INDEXABLE: &str = "m.deleted = 0 AND m.draft = 0
    AND (f.role IS NULL OR f.role NOT IN ('trash', 'junk', 'drafts'))";

impl Store {
    /// Mensajes de una cuenta sin vectores de ese modelo, los más recientes
    /// primero.
    pub fn passages_pending(
        &self,
        account_id: &str,
        model: &str,
        limit: u32,
    ) -> Result<Vec<Pending>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT m.stable_id, max(m.id), f.path, m.from_json
             FROM message m JOIN folder f ON f.id = m.folder_id
             WHERE m.account_id = ?1 AND {INDEXABLE}
               AND NOT EXISTS (SELECT 1 FROM passage p
                               WHERE p.account_id = m.account_id AND p.stable_id = m.stable_id
                                 AND p.model = ?2)
             GROUP BY m.stable_id ORDER BY max(m.date) DESC LIMIT ?3"
        ))?;
        let rows = statement.query_map(params![account_id, model, limit], |row| {
            let from: String = row.get(3)?;
            let from: Vec<crate::Address> = serde_json::from_str(&from).unwrap_or_default();
            Ok(Pending {
                stable_id: row.get(0)?,
                message_pk: row.get(1)?,
                folder_path: row.get(2)?,
                from: from.into_iter().map(|address| address.email).collect(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Los pasajes de un mensaje: lo que su autor escribió, sin citas ni
    /// firmas, con el asunto y el remitente delante para dar contexto.
    pub fn passages_of(&self, message_pk: i64) -> Result<Vec<String>> {
        let header: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT subject, from_json FROM message WHERE id = ?1",
                [message_pk],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((subject, from)) = header else {
            return Ok(Vec::new());
        };
        let from: Vec<crate::Address> = serde_json::from_str(&from).unwrap_or_default();
        let who = from
            .first()
            .map(|address| {
                address
                    .name
                    .clone()
                    .unwrap_or_else(|| address.email.clone())
            })
            .unwrap_or_default();
        let (text, html) = self.body(message_pk)?.unwrap_or_default();
        let full = clean::readable(text.as_deref(), html.as_deref());
        let own = clean::own_words(&full);
        let body = if own.trim().is_empty() { full } else { own };
        let head = format!("{subject}\nDe: {who}");
        let mut passages: Vec<String> = clean::chunks(&body, PASSAGE_CHARS, PASSAGE_OVERLAP)
            .into_iter()
            .take(MAX_PASSAGES)
            .map(|chunk| format!("{head}\n\n{chunk}"))
            .collect();
        if passages.is_empty() {
            passages.push(head);
        }
        Ok(passages)
    }

    /// Guarda los pasajes de un mensaje con sus vectores, en lugar de los que
    /// tuviera. Sin pasajes, deja apuntado que ese mensaje no se indexa.
    pub fn save_passages(
        &mut self,
        account_id: &str,
        stable_id: &str,
        model: &str,
        passages: &[(String, Vec<f32>)],
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM passage WHERE account_id = ?1 AND stable_id = ?2",
            params![account_id, stable_id],
        )?;
        if passages.is_empty() {
            tx.execute(
                "INSERT INTO passage (account_id, stable_id, seq, model, text, vector)
                 VALUES (?1, ?2, 0, ?3, '', x'')",
                params![account_id, stable_id, model],
            )?;
        }
        for (seq, (text, vector)) in passages.iter().enumerate() {
            tx.execute(
                "INSERT INTO passage (account_id, stable_id, seq, model, text, vector)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![account_id, stable_id, seq as i64, model, text, pack(vector)],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Cuántos mensajes de la cuenta tienen ya vectores de ese modelo.
    pub fn passages_progress(&self, account_id: &str, model: &str) -> Result<Progress> {
        let total: i64 = self.conn.query_row(
            &format!(
                "SELECT count(DISTINCT m.stable_id) FROM message m JOIN folder f ON f.id = m.folder_id
                 WHERE m.account_id = ?1 AND {INDEXABLE}"
            ),
            [account_id],
            |row| row.get(0),
        )?;
        let done: i64 = self.conn.query_row(
            &format!(
                "SELECT count(DISTINCT m.stable_id) FROM message m JOIN folder f ON f.id = m.folder_id
                 WHERE m.account_id = ?1 AND {INDEXABLE}
                   AND EXISTS (SELECT 1 FROM passage p
                               WHERE p.account_id = m.account_id AND p.stable_id = m.stable_id
                                 AND p.model = ?2)"
            ),
            params![account_id, model],
            |row| row.get(0),
        )?;
        Ok(Progress {
            done: done.max(0) as u64,
            total: total.max(0) as u64,
        })
    }

    /// Borra los pasajes de mensajes que ya no están y los de otros modelos.
    /// Devuelve cuántos ha quitado.
    pub fn prune_passages(&self, account_id: &str, model: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM passage WHERE account_id = ?1 AND (model <> ?2 OR NOT EXISTS (
                 SELECT 1 FROM message m
                 WHERE m.account_id = passage.account_id AND m.stable_id = passage.stable_id
                   AND m.deleted = 0))",
            params![account_id, model],
        )?)
    }

    /// Olvida qué mensajes se dejaron sin indexar, para volver a mirarlos
    /// cuando cambian las exclusiones.
    pub fn forget_skipped_passages(&self, account_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM passage WHERE account_id = ?1 AND length(vector) = 0",
            [account_id],
        )?;
        Ok(())
    }

    /// Borra todo el índice de una cuenta.
    pub fn forget_passages(&self, account_id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM passage WHERE account_id = ?1", [account_id])?;
        Ok(())
    }

    /// Hilos cuyos mensajes más se parecen a un vector, del más parecido al
    /// menos, con el pasaje que lo justifica. `filters` son los filtros de
    /// la consulta, que se aplican igual que en la búsqueda por palabras.
    pub fn nearest_threads(
        &self,
        account_id: &str,
        model: &str,
        vector: &[f32],
        filters: Option<&Expr>,
        limit: u32,
    ) -> Result<Vec<(i64, String)>> {
        let query = unit(vector);
        // El mejor pasaje de cada mensaje.
        let mut best: std::collections::HashMap<String, (f32, String)> =
            std::collections::HashMap::new();
        {
            let mut statement = self.conn.prepare(
                "SELECT stable_id, text, vector FROM passage
                 WHERE account_id = ?1 AND model = ?2 AND length(vector) > 0",
            )?;
            let mut rows = statement.query(params![account_id, model])?;
            while let Some(row) = rows.next()? {
                let stored = row.get_ref(2)?.as_blob().unwrap_or_default();
                let Some(score) = likeness(&query, stored) else {
                    continue;
                };
                let stable_id: String = row.get(0)?;
                if best.get(&stable_id).is_none_or(|(known, _)| score > *known) {
                    best.insert(stable_id, (score, row.get(1)?));
                }
            }
        }
        let mut ranked: Vec<(String, f32, String)> = best
            .into_iter()
            .map(|(stable_id, (score, text))| (stable_id, score, text))
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let Some(top) = ranked
            .first()
            .map(|first| first.1)
            .filter(|top| *top > 0.05)
        else {
            return Ok(Vec::new());
        };

        let (condition, extra) = match filters {
            Some(filters) => {
                let sql = query::sql(filters);
                (sql.condition, sql.params)
            }
            None => (
                "(f.role IS NULL OR f.role NOT IN ('trash', 'junk'))".to_owned(),
                Vec::new(),
            ),
        };
        let mut statement = self.conn.prepare(&format!(
            "SELECT m.thread_id FROM message m JOIN folder f ON f.id = m.folder_id
             WHERE m.account_id = ? AND m.stable_id = ? AND m.thread_id IS NOT NULL
               AND m.deleted = 0 AND {condition} LIMIT 1"
        ))?;
        let mut found = Vec::new();
        let mut seen = std::collections::HashSet::new();
        // Con filtros, muchos de los parecidos no valen: se mira más abajo.
        for (stable_id, score, text) in ranked.into_iter().take(limit as usize * 20) {
            if score < top * NEAR_ENOUGH || found.len() >= limit as usize {
                break;
            }
            let params = [Value::from(account_id.to_owned()), Value::from(stable_id)]
                .into_iter()
                .chain(extra.iter().cloned());
            let thread: Option<i64> = statement
                .query_row(rusqlite::params_from_iter(params), |row| row.get(0))
                .optional()?;
            if let Some(thread) = thread
                && seen.insert(thread)
            {
                // Del pasaje se enseña el texto, sin la cabecera que se le puso.
                let shown = text
                    .split_once("\n\n")
                    .map_or(text.as_str(), |(_, body)| body);
                let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
                found.push((thread, clean::truncate(&shown, 220).to_owned()));
            }
        }
        Ok(found)
    }

    /// Busca por palabras y, si se da el vector de la consulta, también por
    /// significado, y funde las dos listas (RRF): lo que sale arriba en
    /// cualquiera de las dos sube, y lo que sale en ambas, más.
    ///
    /// `meaning` es el modelo y el vector de [`query::free_text`] de la
    /// consulta.
    pub fn hybrid_search(
        &self,
        account_id: &str,
        query: &str,
        limit: u32,
        meaning: Option<(&str, &[f32])>,
    ) -> Result<Vec<Found>> {
        let Some((model, vector)) = meaning else {
            return self.search_threads(account_id, query, limit);
        };
        let Some(expr) = query::parse(query, self.today()?)? else {
            return Ok(Vec::new());
        };
        let wide = limit.saturating_mul(2).max(20);
        let by_words = self.search_threads(account_id, query, wide)?;
        let filters = query::filters(&expr);
        let by_meaning = self.nearest_threads(account_id, model, vector, filters.as_ref(), wide)?;

        let mut merged: Vec<(f32, Found)> = by_words
            .into_iter()
            .enumerate()
            .map(|(rank, found)| (1.0 / (RRF_K + rank as f32 + 1.0), found))
            .collect();
        for (rank, (thread_id, passage)) in by_meaning.into_iter().enumerate() {
            let score = 1.0 / (RRF_K + rank as f32 + 1.0);
            match merged
                .iter_mut()
                .find(|(_, found)| found.thread.id == thread_id)
            {
                Some((total, found)) => {
                    *total += score;
                    found.meaning = Some(passage);
                }
                None => {
                    if let Some(thread) = self.thread_summary(thread_id)? {
                        merged.push((
                            score,
                            Found {
                                thread,
                                subject: None,
                                excerpt: None,
                                meaning: Some(passage),
                            },
                        ));
                    }
                }
            }
        }
        merged.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| b.1.thread.last_date.cmp(&a.1.thread.last_date))
        });
        merged.truncate(limit as usize);
        Ok(merged.into_iter().map(|(_, found)| found).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::RemoteState;
    use crate::{FolderRole, mime};

    const A: &str = "a";
    const MODEL: &str = "prueba";

    /// Un «modelo» de juguete: cada dimensión es un tema.
    fn embed(text: &str) -> Vec<f32> {
        let text = text.to_lowercase();
        let topic =
            |words: &[&str]| words.iter().filter(|word| text.contains(*word)).count() as f32;
        vec![
            topic(&["factura", "pago", "importe", "recibo", "cobro"]),
            topic(&["hosting", "servidor", "dominio", "alojamiento"]),
            topic(&["comer", "cena", "restaurante", "menú"]),
            topic(&["viaje", "vuelo", "tren", "billete"]),
        ]
    }

    fn mailbox() -> (Store, i64, i64) {
        let mut store = Store::open_in_memory().unwrap();
        store.upsert_account(A, "ana@cuelebre.test", "Ana").unwrap();
        let inbox = store
            .upsert_folder(A, "INBOX", Some("/"), Some(FolderRole::Inbox), true)
            .unwrap();
        let trash = store
            .upsert_folder(A, "Papelera", Some("/"), Some(FolderRole::Trash), true)
            .unwrap();
        let mails = [
            (
                inbox,
                1,
                "pagos@nube.example",
                "Recibo de marzo",
                "Adjuntamos el recibo del alojamiento de tu dominio. Importe: 48 euros.",
            ),
            (
                inbox,
                2,
                "diana@cuelebre.test",
                "¿Viernes?",
                "¿Te apuntas a comer el viernes? Hay menú nuevo en el restaurante.",
            ),
            (
                inbox,
                3,
                "renfe@tren.example",
                "Tu billete",
                "Aquí tienes el billete de tren para tu viaje del lunes.",
            ),
            (
                trash,
                1,
                "spam@nube.example",
                "Cobro pendiente",
                "Último aviso de cobro del servidor. Importe y recibo adjuntos.",
            ),
        ];
        for (folder, uid, from, subject, body) in mails {
            let raw = format!(
                "From: {from}\r\nTo: ana@cuelebre.test\r\nSubject: {subject}\r\n\
                 Date: Mon, 0{uid} Mar 2026 10:00:00 +0000\r\nMessage-ID: <{folder}-{uid}@x>\r\n\r\n{body}\r\n"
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
        (store, inbox, trash)
    }

    /// Indexa todo lo pendiente, como haría la aplicación.
    fn index(store: &mut Store) -> usize {
        let pending = store.passages_pending(A, MODEL, 100).unwrap();
        for message in &pending {
            let passages: Vec<(String, Vec<f32>)> = store
                .passages_of(message.message_pk)
                .unwrap()
                .into_iter()
                .map(|text| {
                    let vector = embed(&text);
                    (text, vector)
                })
                .collect();
            store
                .save_passages(A, &message.stable_id, MODEL, &passages)
                .unwrap();
        }
        pending.len()
    }

    fn subjects(found: &[Found]) -> Vec<&str> {
        found
            .iter()
            .map(|found| found.thread.subject.as_str())
            .collect()
    }

    #[test]
    fn indexing_is_incremental_and_follows_what_is_deleted() {
        let (mut store, inbox, _) = mailbox();
        assert_eq!(
            store.passages_progress(A, MODEL).unwrap(),
            Progress { done: 0, total: 3 }
        );
        let pending = store.passages_pending(A, MODEL, 2).unwrap();
        // Los más recientes primero, y la papelera no cuenta.
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].from, ["renfe@tren.example"]);
        assert_eq!(pending[0].folder_path, "INBOX");
        assert_eq!(index(&mut store), 3);
        assert_eq!(index(&mut store), 0);
        assert_eq!(
            store.passages_progress(A, MODEL).unwrap(),
            Progress { done: 3, total: 3 }
        );
        let passages = store.passages_of(pending[0].message_pk).unwrap();
        assert!(
            passages[0].starts_with("Tu billete\nDe: renfe@tren.example\n\nAquí tienes"),
            "{passages:?}"
        );

        // Al borrarse un mensaje, sus pasajes sobran.
        store.delete_messages(inbox, &[3]).unwrap();
        assert_eq!(store.prune_passages(A, MODEL).unwrap(), 1);
        assert_eq!(
            store.passages_progress(A, MODEL).unwrap(),
            Progress { done: 2, total: 2 }
        );
        // Con otro modelo, los vectores viejos no valen y hay que rehacerlos.
        assert_eq!(store.passages_pending(A, "otro", 10).unwrap().len(), 2);
        assert_eq!(store.prune_passages(A, "otro").unwrap(), 2);
    }

    #[test]
    fn a_question_finds_mail_that_does_not_share_its_words() {
        let (mut store, ..) = mailbox();
        index(&mut store);
        let query = "factura del hosting";
        // Por palabras no sale nada: el correo dice «recibo» y «alojamiento».
        assert!(store.search_threads(A, query, 10).unwrap().is_empty());
        let vector = embed(query);
        let found = store
            .hybrid_search(A, query, 10, Some((MODEL, &vector)))
            .unwrap();
        // La papelera queda fuera, como en la búsqueda por palabras.
        assert_eq!(subjects(&found), ["Recibo de marzo"]);
        assert!(
            found[0]
                .meaning
                .as_deref()
                .unwrap()
                .starts_with("Adjuntamos el recibo")
        );
        assert_eq!(found[0].excerpt, None);
        // Sin vector, es la búsqueda de siempre.
        assert!(store.hybrid_search(A, query, 10, None).unwrap().is_empty());
        // Lo que no se parece a nada no trae resultados de relleno.
        let nothing = embed("zzz");
        assert!(
            store
                .hybrid_search(A, "zzz", 10, Some((MODEL, &nothing)))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn filters_apply_to_both_and_agreeing_results_come_first() {
        let (mut store, ..) = mailbox();
        index(&mut store);
        let vector = embed("recibo del servidor");
        // Pedida la papelera, sale lo de la papelera y solo eso.
        let found = store
            .hybrid_search(A, "recibo servidor in:trash", 10, Some((MODEL, &vector)))
            .unwrap();
        assert_eq!(subjects(&found), ["Cobro pendiente"]);
        // Un filtro de remitente descarta lo parecido que es de otra persona.
        let found = store
            .hybrid_search(A, "recibo from:diana", 10, Some((MODEL, &vector)))
            .unwrap();
        assert!(found.is_empty(), "{:?}", subjects(&found));

        // «recibo» está en un correo y se parece a él: sale el primero, con las dos razones.
        let vector = embed("recibo comer");
        let found = store
            .hybrid_search(A, "recibo", 10, Some((MODEL, &vector)))
            .unwrap();
        assert_eq!(found[0].thread.subject, "Recibo de marzo");
        assert!(found[0].excerpt.is_some() && found[0].meaning.is_some());
    }

    #[test]
    fn a_message_left_out_is_not_asked_for_again_until_told() {
        let (mut store, ..) = mailbox();
        let pending = store.passages_pending(A, MODEL, 1).unwrap();
        store
            .save_passages(A, &pending[0].stable_id, MODEL, &[])
            .unwrap();
        assert_eq!(store.passages_pending(A, MODEL, 10).unwrap().len(), 2);
        let vector = embed("billete de tren");
        assert!(
            store
                .nearest_threads(A, MODEL, &vector, None, 5)
                .unwrap()
                .is_empty()
        );
        store.forget_skipped_passages(A).unwrap();
        assert_eq!(store.passages_pending(A, MODEL, 10).unwrap().len(), 3);
        store.forget_passages(A).unwrap();
    }

    /// Mide cuánto tarda comparar con muchos pasajes. Para el ADR 0004:
    /// `CUELEBRE_PASSAGES=100000 cargo test --release -p cuelebre-core big_indexes -- --ignored --nocapture`
    #[test]
    #[ignore = "medición, no comprobación"]
    fn big_indexes_are_searched() {
        let count: usize = std::env::var("CUELEBRE_PASSAGES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(5_000);
        const SIZE: usize = 768;
        let (store, ..) = mailbox();
        // Números que parecen al azar, sin depender de nada de fuera.
        let mut seed = 0x9e37_79b9_u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32) - 0.5
        };
        let tx = store.conn.unchecked_transaction().unwrap();
        for i in 0..count {
            let vector: Vec<f32> = (0..SIZE).map(|_| next()).collect();
            tx.execute(
                "INSERT INTO passage (account_id, stable_id, seq, model, text, vector)
                 VALUES (?1, ?2, 0, ?3, 'texto', ?4)",
                params![A, format!("m{i}"), MODEL, pack(&vector)],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let query: Vec<f32> = (0..SIZE).map(|_| next()).collect();
        let started = std::time::Instant::now();
        store.nearest_threads(A, MODEL, &query, None, 20).unwrap();
        println!("{count} pasajes de {SIZE}: {:?}", started.elapsed());
    }

    #[test]
    fn vectors_of_another_size_are_ignored() {
        assert_eq!(likeness(&[1.0, 0.0], &pack(&[3.0, 0.0])), Some(1.0));
        assert_eq!(likeness(&[1.0, 0.0], &pack(&[1.0, 0.0, 0.0])), None);
        assert_eq!(likeness(&unit(&[0.0, 0.0]), &pack(&[0.0, 0.0])), Some(0.0));
    }
}
