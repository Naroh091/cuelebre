// SPDX-License-Identifier: GPL-3.0-only

//! Personas con las que se ha cruzado correo, para sugerirlas al escribir una
//! dirección. Sale solo de los mensajes guardados en este equipo.

use rusqlite::{Connection, params};

use crate::model::Address;
use crate::store::{Store, StoreError, fts_query};

type Result<T> = std::result::Result<T, StoreError>;

/// Lo que se mira de un mensaje para saber quién aparece en él.
pub(crate) struct Seen<'a> {
    pub account_id: &'a str,
    pub stable_id: &'a str,
    pub date: Option<i64>,
    pub from: &'a [Address],
    pub to: &'a [Address],
    pub cc: &'a [Address],
    pub bcc: &'a [Address],
    /// Viene de una lista de correo: no interesa quien la envía.
    pub is_list: bool,
}

/// Cuenta un mensaje una sola vez, aunque tenga copias en varias carpetas o
/// cambie de sitio.
pub(crate) fn count(conn: &Connection, seen: &Seen<'_>) -> Result<()> {
    let new = conn
        .prepare_cached(
            "INSERT OR IGNORE INTO correspondent_message (account_id, stable_id) VALUES (?1, ?2)",
        )?
        .execute(params![seen.account_id, seen.stable_id])?
        > 0;
    if !new {
        return Ok(());
    }
    let own: Vec<String> = conn
        .prepare_cached("SELECT lower(email) FROM account")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let is_own = |address: &Address| own.contains(&address.email.to_lowercase());
    let sent = seen.from.iter().any(is_own);

    let recipients = seen.to.iter().chain(seen.cc).chain(seen.bcc);
    if sent {
        for address in recipients {
            note(conn, seen, address, &is_own, 1, 0)?;
        }
    } else if !seen.is_list {
        for address in seen.from {
            note(conn, seen, address, &is_own, 0, 1)?;
        }
        // Quien iba en copia también puede interesar, aunque cuenta menos.
        for address in recipients {
            note(conn, seen, address, &is_own, 0, 0)?;
        }
    }
    Ok(())
}

fn note(
    conn: &Connection,
    seen: &Seen<'_>,
    address: &Address,
    is_own: &impl Fn(&Address) -> bool,
    sent: i64,
    received: i64,
) -> Result<()> {
    if is_own(address) || !address.looks_valid() {
        return Ok(());
    }
    let email = address.email.to_lowercase();
    // Hay quien pone la propia dirección como nombre: no aporta nada.
    let name = address
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case(&email));
    let (id, name): (i64, Option<String>) = conn
        .prepare_cached(
            "INSERT INTO correspondent (account_id, email, name, sent, received, last_date)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (account_id, email) DO UPDATE SET
                 sent = sent + ?4, received = received + ?5,
                 -- Se queda el nombre más reciente.
                 name = CASE WHEN ?3 IS NOT NULL AND (name IS NULL OR ?6 >= last_date)
                             THEN ?3 ELSE name END,
                 last_date = max(last_date, ?6)
             RETURNING id, name",
        )?
        .query_row(
            params![
                seen.account_id,
                email,
                name,
                sent,
                received,
                seen.date.unwrap_or_default()
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
    conn.prepare_cached("DELETE FROM correspondent_fts WHERE rowid = ?1")?
        .execute([id])?;
    conn.prepare_cached("INSERT INTO correspondent_fts (rowid, name, email) VALUES (?1, ?2, ?3)")?
        .execute(params![id, name.unwrap_or_default(), email])?;
    Ok(())
}

/// Cuenta los mensajes que ya estaban guardados antes de existir estas tablas.
pub(crate) fn count_stored(conn: &Connection) -> Result<()> {
    let mut statement = conn.prepare(
        "SELECT m.account_id, m.stable_id, coalesce(m.date, m.internal_date), m.from_json,
                m.to_json, m.cc_json, m.bcc_json, m.is_list
         FROM message m JOIN folder f ON f.id = m.folder_id
         WHERE m.draft = 0 AND coalesce(f.role, '') NOT IN ('junk', 'trash', 'drafts')",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let list = |index: usize| -> Result<Vec<Address>> {
            Ok(serde_json::from_str(&row.get::<_, String>(index)?).unwrap_or_default())
        };
        count(
            conn,
            &Seen {
                account_id: &row.get::<_, String>(0)?,
                stable_id: &row.get::<_, String>(1)?,
                date: row.get(2)?,
                from: &list(3)?,
                to: &list(4)?,
                cc: &list(5)?,
                bcc: &list(6)?,
                is_list: row.get(7)?,
            },
        )?;
    }
    Ok(())
}

impl Store {
    /// Personas cuyo nombre o dirección tiene palabras que empiezan como las
    /// escritas. Primero con quien más se escribe el usuario y más
    /// recientemente; haberle escrito pesa más que haber recibido correo suyo.
    /// Alguien conocido en varias cuentas aparece una vez.
    pub fn suggest_addresses(&self, text: &str, now: i64, limit: u32) -> Result<Vec<Address>> {
        // Sin letras ni números, la consulta no tendría nada que buscar.
        if !text.chars().any(char::is_alphanumeric) {
            return Ok(Vec::new());
        }
        let mut statement = self.conn.prepare_cached(
            "SELECT c.email, c.name, max(c.last_date),
                    sum((3.0 * c.sent + c.received + 0.3)
                        / (1.0 + max(0, ?2 - c.last_date) / 2592000.0)) AS score
             FROM correspondent_fts f JOIN correspondent c ON c.id = f.rowid
             WHERE correspondent_fts MATCH ?1
             GROUP BY c.email ORDER BY score DESC, c.email LIMIT ?3",
        )?;
        let rows = statement.query_map(params![fts_query(text), now, limit], |row| {
            Ok(Address {
                email: row.get(0)?,
                name: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime;
    use crate::model::FolderRole;
    use crate::store::RemoteState;

    const DAY: i64 = 86_400;
    const NOW: i64 = 1_790_000_000;

    struct Mailbox {
        store: Store,
        uid: u32,
    }

    impl Mailbox {
        fn new() -> Self {
            let store = Store::open_in_memory().unwrap();
            store.upsert_account("a", "ana@cuelebre.test", "").unwrap();
            for (path, role) in [
                ("INBOX", FolderRole::Inbox),
                ("Archive", FolderRole::Archive),
                ("Junk", FolderRole::Junk),
            ] {
                store
                    .upsert_folder("a", path, None, Some(role), true)
                    .unwrap();
            }
            Self { store, uid: 0 }
        }

        fn add(&mut self, folder: &str, id: &str, headers: &str, days_ago: i64) {
            self.uid += 1;
            let raw = format!("Message-ID: <{id}@x.test>\r\n{headers}\r\n\r\nhola\r\n");
            let mut parsed = mime::parse("a", raw.as_bytes()).unwrap();
            parsed.date = Some(NOW - days_ago * DAY);
            let folder = self.store.folder_by_path("a", folder).unwrap().unwrap();
            let state = RemoteState {
                uid: self.uid,
                ..RemoteState::default()
            };
            self.store
                .upsert_message("a", folder.id, &state, &parsed, true)
                .unwrap();
        }

        fn suggest(&self, text: &str) -> Vec<String> {
            self.store
                .suggest_addresses(text, NOW, 10)
                .unwrap()
                .into_iter()
                .map(|address| address.email)
                .collect()
        }
    }

    #[test]
    fn people_are_found_by_any_word_without_accents() {
        let mut mailbox = Mailbox::new();
        mailbox.add(
            "INBOX",
            "1",
            "From: =?utf-8?q?Jos=C3=A9_Mu=C3=B1oz?= <jmunoz@reformas.test>\r\nTo: ana@cuelebre.test",
            1,
        );
        for text in ["jose", "Muñ", "mun", "jmunoz@ref", "reformas", "muñoz jo"] {
            assert_eq!(mailbox.suggest(text), ["jmunoz@reformas.test"], "{text}");
        }
        for text in ["", "  ", "\"", "@", "ose", "pedro"] {
            assert!(mailbox.suggest(text).is_empty(), "{text}");
        }
        // La propia dirección no se sugiere.
        assert!(mailbox.suggest("ana").is_empty());
    }

    #[test]
    fn those_you_write_to_come_first_and_recent_beats_old() {
        let mut mailbox = Mailbox::new();
        for n in 0..2 {
            mailbox.add("INBOX", &format!("r{n}"), "From: bea.r@x.test", 1);
        }
        mailbox.add(
            "INBOX",
            "s",
            "From: ana@cuelebre.test\r\nTo: bea.s@x.test",
            1,
        );
        mailbox.add(
            "INBOX",
            "v",
            "From: ana@cuelebre.test\r\nTo: bea.vieja@x.test",
            900,
        );
        assert_eq!(
            mailbox.suggest("bea"),
            ["bea.s@x.test", "bea.r@x.test", "bea.vieja@x.test"]
        );
    }

    #[test]
    fn moving_a_message_does_not_count_it_again() {
        let mut mailbox = Mailbox::new();
        mailbox.add("INBOX", "1", "From: bea@x.test", 1);
        mailbox.add("Archive", "1", "From: bea@x.test", 1);
        let received: i64 = mailbox
            .store
            .conn
            .query_row("SELECT received FROM correspondent", [], |row| row.get(0))
            .unwrap();
        assert_eq!(received, 1);
    }

    #[test]
    fn lists_spam_and_broken_addresses_are_left_out() {
        let mut mailbox = Mailbox::new();
        mailbox.add(
            "INBOX",
            "1",
            "From: boletin@x.test\r\nList-Id: <b.x.test>",
            1,
        );
        mailbox.add("Junk", "2", "From: premio@x.test", 1);
        mailbox.add("INBOX", "3", "From: sin-arroba", 1);
        assert!(mailbox.suggest("x").is_empty());
        assert!(mailbox.suggest("sin").is_empty());
    }

    #[test]
    fn mail_stored_before_this_existed_is_counted() {
        let mut mailbox = Mailbox::new();
        mailbox.add("INBOX", "1", "From: Bea Castro <bea@x.test>", 1);
        mailbox.add("Junk", "2", "From: premio@x.test", 1);
        mailbox
            .store
            .conn
            .execute_batch(
                "DELETE FROM correspondent; DELETE FROM correspondent_fts;
                 DELETE FROM correspondent_message;",
            )
            .unwrap();
        assert!(mailbox.suggest("bea").is_empty());
        count_stored(&mailbox.store.conn).unwrap();
        assert_eq!(mailbox.suggest("castro"), ["bea@x.test"]);
        assert!(mailbox.suggest("premio").is_empty());
    }

    #[test]
    fn removing_the_account_forgets_its_people() {
        let mut mailbox = Mailbox::new();
        mailbox.add("INBOX", "1", "From: bea@x.test", 1);
        mailbox.store.delete_account("a").unwrap();
        let left: i64 = mailbox
            .store
            .conn
            .query_row(
                "SELECT (SELECT count(*) FROM correspondent)
                      + (SELECT count(*) FROM correspondent_fts)
                      + (SELECT count(*) FROM correspondent_message)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
    }
}
