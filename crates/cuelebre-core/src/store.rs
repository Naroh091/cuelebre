// SPDX-License-Identifier: GPL-3.0-only

//! Almacenamiento local en SQLite.
//!
//! El almacén es el único dueño del fichero de base de datos (ADR 0002). El
//! esquema se crea y se actualiza con migraciones numeradas; la versión
//! aplicada se guarda en `PRAGMA user_version`.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::mime::ParsedMessage;
use crate::model::{Address, FolderRole, MessageFlags};

/// Migraciones en orden. Nunca se edita una ya publicada: se añade otra.
const MIGRATIONS: &[&str] = &[
    // 1: cuentas, carpetas, hilos, mensajes, cuerpos, adjuntos y búsqueda.
    r"
    CREATE TABLE account (
        id            TEXT PRIMARY KEY,
        email         TEXT NOT NULL,
        display_name  TEXT NOT NULL DEFAULT '',
        provider      TEXT NOT NULL DEFAULT 'imap',
        settings      TEXT NOT NULL DEFAULT '{}',
        created_at    INTEGER NOT NULL DEFAULT (unixepoch())
    ) STRICT;

    CREATE TABLE folder (
        id              INTEGER PRIMARY KEY,
        account_id      TEXT NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        path            TEXT NOT NULL,
        delimiter       TEXT,
        role            TEXT,
        selectable      INTEGER NOT NULL DEFAULT 1,
        -- Estado de sincronización IMAP.
        uid_validity    INTEGER,
        uid_next        INTEGER,
        highest_modseq  INTEGER,
        UNIQUE (account_id, path)
    ) STRICT;

    CREATE TABLE thread (
        id               INTEGER PRIMARY KEY,
        account_id       TEXT NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        subject          TEXT NOT NULL DEFAULT '',
        snippet          TEXT NOT NULL DEFAULT '',
        first_date       INTEGER,
        last_date        INTEGER,
        message_count    INTEGER NOT NULL DEFAULT 0,
        unread_count     INTEGER NOT NULL DEFAULT 0,
        flagged_count    INTEGER NOT NULL DEFAULT 0,
        attachment_count INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    CREATE INDEX thread_by_date ON thread (account_id, last_date DESC);

    -- Una fila por copia de un mensaje en una carpeta. El mismo mensaje en dos
    -- carpetas comparte stable_id.
    CREATE TABLE message (
        id              INTEGER PRIMARY KEY,
        account_id      TEXT NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        folder_id       INTEGER NOT NULL REFERENCES folder(id) ON DELETE CASCADE,
        uid             INTEGER NOT NULL,
        stable_id       TEXT NOT NULL,
        thread_id       INTEGER REFERENCES thread(id) ON DELETE SET NULL,
        message_id      TEXT,
        subject         TEXT NOT NULL DEFAULT '',
        snippet         TEXT NOT NULL DEFAULT '',
        date            INTEGER,
        internal_date   INTEGER,
        size            INTEGER NOT NULL DEFAULT 0,
        -- Listas de direcciones en JSON: [{name, email}].
        from_json       TEXT NOT NULL DEFAULT '[]',
        to_json         TEXT NOT NULL DEFAULT '[]',
        cc_json         TEXT NOT NULL DEFAULT '[]',
        bcc_json        TEXT NOT NULL DEFAULT '[]',
        reply_to_json   TEXT NOT NULL DEFAULT '[]',
        seen            INTEGER NOT NULL DEFAULT 0,
        flagged         INTEGER NOT NULL DEFAULT 0,
        answered        INTEGER NOT NULL DEFAULT 0,
        draft           INTEGER NOT NULL DEFAULT 0,
        deleted         INTEGER NOT NULL DEFAULT 0,
        modseq          INTEGER,
        is_list         INTEGER NOT NULL DEFAULT 0,
        has_attachments INTEGER NOT NULL DEFAULT 0,
        -- 0: solo cabeceras. 1: cuerpo descargado.
        has_body        INTEGER NOT NULL DEFAULT 0,
        UNIQUE (folder_id, uid)
    ) STRICT;
    CREATE INDEX message_by_stable_id ON message (stable_id);
    CREATE INDEX message_by_message_id ON message (account_id, message_id);
    CREATE INDEX message_by_thread ON message (thread_id, date);
    CREATE INDEX message_by_folder_date ON message (folder_id, date DESC);

    -- Cabeceras In-Reply-To y References, para agrupar en hilos.
    CREATE TABLE message_reference (
        message_pk   INTEGER NOT NULL REFERENCES message(id) ON DELETE CASCADE,
        position     INTEGER NOT NULL,
        referenced   TEXT NOT NULL,
        PRIMARY KEY (message_pk, position)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX message_reference_by_target ON message_reference (referenced);

    CREATE TABLE message_body (
        message_pk  INTEGER PRIMARY KEY REFERENCES message(id) ON DELETE CASCADE,
        text        TEXT,
        html        TEXT,
        fetched_at  INTEGER NOT NULL DEFAULT (unixepoch())
    ) STRICT;

    CREATE TABLE attachment (
        id            INTEGER PRIMARY KEY,
        message_pk    INTEGER NOT NULL REFERENCES message(id) ON DELETE CASCADE,
        part_index    INTEGER NOT NULL,
        filename      TEXT,
        content_type  TEXT NOT NULL,
        size          INTEGER NOT NULL,
        content_id    TEXT,
        inline        INTEGER NOT NULL DEFAULT 0,
        UNIQUE (message_pk, part_index)
    ) STRICT;

    -- Etiquetas de Gmail (X-GM-LABELS).
    CREATE TABLE message_label (
        message_pk  INTEGER NOT NULL REFERENCES message(id) ON DELETE CASCADE,
        label       TEXT NOT NULL,
        PRIMARY KEY (message_pk, label)
    ) STRICT, WITHOUT ROWID;

    -- Búsqueda de texto completo. rowid = message.id.
    CREATE VIRTUAL TABLE message_fts USING fts5 (
        subject, sender, recipients, body,
        tokenize = 'unicode61 remove_diacritics 2'
    );
    ",
];

/// Errores del almacén.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("error de SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error(
        "la base de datos es de una versión más nueva ({found}) que este programa ({supported})"
    )]
    TooNew { found: u32, supported: u32 },
    #[error("dato JSON no válido: {0}")]
    Json(#[from] serde_json::Error),
}

type Result<T> = std::result::Result<T, StoreError>;

/// Una carpeta tal como se guarda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub id: i64,
    pub account_id: String,
    pub path: String,
    pub delimiter: Option<String>,
    pub role: Option<FolderRole>,
    pub selectable: bool,
    pub uid_validity: Option<u32>,
    pub uid_next: Option<u32>,
    pub highest_modseq: Option<u64>,
}

/// Datos de un mensaje que aporta el servidor IMAP y no el propio mensaje.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemoteState {
    pub uid: u32,
    pub flags: MessageFlags,
    pub size: u64,
    pub internal_date: Option<i64>,
    pub modseq: Option<u64>,
}

/// Fila resumida de un mensaje, para listas y resultados de búsqueda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageSummary {
    pub id: i64,
    pub folder_id: i64,
    pub uid: u32,
    pub stable_id: String,
    pub subject: String,
    pub snippet: String,
    pub date: Option<i64>,
    pub from: Vec<Address>,
    pub flags: MessageFlags,
    pub has_attachments: bool,
    pub has_body: bool,
}

const SUMMARY_COLUMNS: &str = "m.id, m.folder_id, m.uid, m.stable_id, m.subject, m.snippet, \
     m.date, m.from_json, m.seen, m.flagged, m.answered, m.draft, m.deleted, \
     m.has_attachments, m.has_body";

fn summary_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MessageSummary> {
    let from_json: String = row.get(7)?;
    Ok(MessageSummary {
        id: row.get(0)?,
        folder_id: row.get(1)?,
        uid: row.get(2)?,
        stable_id: row.get(3)?,
        subject: row.get(4)?,
        snippet: row.get(5)?,
        date: row.get(6)?,
        from: serde_json::from_str(&from_json).unwrap_or_default(),
        flags: MessageFlags {
            seen: row.get(8)?,
            flagged: row.get(9)?,
            answered: row.get(10)?,
            draft: row.get(11)?,
            deleted: row.get(12)?,
        },
        has_attachments: row.get(13)?,
        has_body: row.get(14)?,
    })
}

fn folder_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Folder> {
    let role: Option<String> = row.get(4)?;
    Ok(Folder {
        id: row.get(0)?,
        account_id: row.get(1)?,
        path: row.get(2)?,
        delimiter: row.get(3)?,
        role: role.as_deref().and_then(FolderRole::parse),
        selectable: row.get(5)?,
        uid_validity: row.get(6)?,
        uid_next: row.get(7)?,
        highest_modseq: row.get::<_, Option<i64>>(8)?.map(|value| value as u64),
    })
}

const FOLDER_COLUMNS: &str =
    "id, account_id, path, delimiter, role, selectable, uid_validity, uid_next, highest_modseq";

/// Convierte lo que escribe el usuario en una consulta FTS5 segura: cada
/// palabra se busca como prefijo y ningún carácter se interpreta como operador.
fn fts_query(input: &str) -> String {
    input
        .split_whitespace()
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

fn names_and_emails(lists: &[&[Address]]) -> String {
    lists
        .iter()
        .flat_map(|list| list.iter())
        .map(|address| {
            format!(
                "{} {}",
                address.name.as_deref().unwrap_or_default(),
                address.email
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Almacén local. Una instancia equivale a una conexión de escritura.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Abre (o crea) la base de datos en `path` y aplica las migraciones pendientes.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn)
    }

    /// Base de datos en memoria, para pruebas.
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let current: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let supported = MIGRATIONS.len() as u32;
        if current > supported {
            return Err(StoreError::TooNew {
                found: current,
                supported,
            });
        }
        for (index, migration) in MIGRATIONS.iter().enumerate().skip(current as usize) {
            let tx = conn.transaction()?;
            tx.execute_batch(migration)?;
            tx.pragma_update(None, "user_version", index as u32 + 1)?;
            tx.commit()?;
        }
        Ok(Self { conn })
    }

    /// Versión del esquema aplicada.
    pub fn schema_version(&self) -> Result<u32> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    /// Crea la cuenta o actualiza su dirección y nombre.
    pub fn upsert_account(&self, id: &str, email: &str, display_name: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO account (id, email, display_name) VALUES (?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET email = ?2, display_name = ?3",
            params![id, email, display_name],
        )?;
        Ok(())
    }

    /// Borra la cuenta y todo lo que cuelga de ella.
    pub fn delete_account(&mut self, id: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM message_fts WHERE rowid IN (SELECT id FROM message WHERE account_id = ?1)",
            [id],
        )?;
        tx.execute("DELETE FROM account WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// Crea la carpeta o actualiza sus atributos. No toca el estado de sincronización.
    pub fn upsert_folder(
        &self,
        account_id: &str,
        path: &str,
        delimiter: Option<&str>,
        role: Option<FolderRole>,
        selectable: bool,
    ) -> Result<i64> {
        Ok(self.conn.query_row(
            "INSERT INTO folder (account_id, path, delimiter, role, selectable)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (account_id, path)
             DO UPDATE SET delimiter = ?3, role = ?4, selectable = ?5
             RETURNING id",
            params![
                account_id,
                path,
                delimiter,
                role.map(FolderRole::as_str),
                selectable
            ],
            |row| row.get(0),
        )?)
    }

    /// Carpetas de una cuenta, ordenadas por ruta.
    pub fn folders(&self, account_id: &str) -> Result<Vec<Folder>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {FOLDER_COLUMNS} FROM folder WHERE account_id = ?1 ORDER BY path"
        ))?;
        let rows = statement.query_map([account_id], folder_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Una carpeta por su ruta.
    pub fn folder_by_path(&self, account_id: &str, path: &str) -> Result<Option<Folder>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {FOLDER_COLUMNS} FROM folder WHERE account_id = ?1 AND path = ?2"),
                params![account_id, path],
                folder_from_row,
            )
            .optional()?)
    }

    /// Borra una carpeta y sus mensajes.
    pub fn delete_folder(&mut self, folder_id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM message_fts WHERE rowid IN (SELECT id FROM message WHERE folder_id = ?1)",
            [folder_id],
        )?;
        tx.execute("DELETE FROM folder WHERE id = ?1", [folder_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Guarda el punto hasta el que se ha sincronizado una carpeta.
    ///
    /// Si `uid_validity` cambia respecto al valor guardado, los UID antiguos
    /// ya no valen y se borran todos los mensajes de la carpeta (RFC 3501, 2.3.1.1).
    /// Devuelve `true` en ese caso.
    pub fn set_folder_sync_state(
        &mut self,
        folder_id: i64,
        uid_validity: u32,
        uid_next: Option<u32>,
        highest_modseq: Option<u64>,
    ) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let previous: Option<u32> = tx.query_row(
            "SELECT uid_validity FROM folder WHERE id = ?1",
            [folder_id],
            |row| row.get(0),
        )?;
        let reset = previous.is_some_and(|previous| previous != uid_validity);
        if reset {
            tx.execute(
                "DELETE FROM message_fts WHERE rowid IN (SELECT id FROM message WHERE folder_id = ?1)",
                [folder_id],
            )?;
            tx.execute("DELETE FROM message WHERE folder_id = ?1", [folder_id])?;
        }
        tx.execute(
            "UPDATE folder SET uid_validity = ?2, uid_next = ?3, highest_modseq = ?4 WHERE id = ?1",
            params![
                folder_id,
                uid_validity,
                uid_next,
                highest_modseq.map(|value| value as i64)
            ],
        )?;
        tx.commit()?;
        Ok(reset)
    }

    /// Guarda un mensaje, o lo actualiza si ya existe en esa carpeta con ese UID.
    ///
    /// `with_body` indica si `parsed` procede del mensaje completo. Si es así se
    /// guardan también el cuerpo y los adjuntos; si no, solo las cabeceras, y un
    /// cuerpo ya guardado se conserva.
    pub fn upsert_message(
        &mut self,
        account_id: &str,
        folder_id: i64,
        remote: &RemoteState,
        parsed: &ParsedMessage,
        with_body: bool,
    ) -> Result<i64> {
        let tx = self.conn.transaction()?;
        let id: i64 = tx.query_row(
            "INSERT INTO message (
                 account_id, folder_id, uid, stable_id, message_id, subject, snippet, date,
                 internal_date, size, from_json, to_json, cc_json, bcc_json, reply_to_json,
                 seen, flagged, answered, draft, deleted, modseq, is_list, has_attachments, has_body
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                       ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)
             ON CONFLICT (folder_id, uid) DO UPDATE SET
                 stable_id = excluded.stable_id, message_id = excluded.message_id,
                 subject = excluded.subject, date = excluded.date,
                 internal_date = excluded.internal_date, size = excluded.size,
                 from_json = excluded.from_json, to_json = excluded.to_json,
                 cc_json = excluded.cc_json, bcc_json = excluded.bcc_json,
                 reply_to_json = excluded.reply_to_json,
                 seen = excluded.seen, flagged = excluded.flagged, answered = excluded.answered,
                 draft = excluded.draft, deleted = excluded.deleted, modseq = excluded.modseq,
                 is_list = excluded.is_list,
                 snippet = CASE WHEN excluded.has_body THEN excluded.snippet ELSE snippet END,
                 has_attachments = CASE WHEN excluded.has_body
                                        THEN excluded.has_attachments ELSE has_attachments END,
                 has_body = max(has_body, excluded.has_body)
             RETURNING id",
            params![
                account_id,
                folder_id,
                remote.uid,
                parsed.stable_id,
                parsed.message_id,
                parsed.subject,
                parsed.snippet,
                parsed.date,
                remote.internal_date,
                remote.size as i64,
                serde_json::to_string(&parsed.from)?,
                serde_json::to_string(&parsed.to)?,
                serde_json::to_string(&parsed.cc)?,
                serde_json::to_string(&parsed.bcc)?,
                serde_json::to_string(&parsed.reply_to)?,
                remote.flags.seen,
                remote.flags.flagged,
                remote.flags.answered,
                remote.flags.draft,
                remote.flags.deleted,
                remote.modseq.map(|value| value as i64),
                parsed.is_list,
                !parsed.attachments.is_empty(),
                with_body,
            ],
            |row| row.get(0),
        )?;

        tx.execute("DELETE FROM message_reference WHERE message_pk = ?1", [id])?;
        let references = parsed.references.iter().chain(
            // In-Reply-To va al final: es el antecesor directo.
            parsed
                .in_reply_to
                .iter()
                .filter(|target| !parsed.references.contains(target)),
        );
        for (position, referenced) in references.enumerate() {
            tx.execute(
                "INSERT INTO message_reference (message_pk, position, referenced) VALUES (?1, ?2, ?3)",
                params![id, position as i64, referenced],
            )?;
        }

        if with_body {
            tx.execute(
                "INSERT INTO message_body (message_pk, text, html) VALUES (?1, ?2, ?3)
                 ON CONFLICT (message_pk)
                 DO UPDATE SET text = ?2, html = ?3, fetched_at = unixepoch()",
                params![id, parsed.text, parsed.html],
            )?;
            tx.execute("DELETE FROM attachment WHERE message_pk = ?1", [id])?;
            for attachment in &parsed.attachments {
                tx.execute(
                    "INSERT INTO attachment
                         (message_pk, part_index, filename, content_type, size, content_id, inline)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        id,
                        attachment.part_index,
                        attachment.filename,
                        attachment.content_type,
                        attachment.size as i64,
                        attachment.content_id,
                        attachment.inline,
                    ],
                )?;
            }
        }

        // El índice de búsqueda conserva el cuerpo si esta vez solo llegan cabeceras.
        let indexed_body: Option<String> = if with_body {
            parsed.text.clone()
        } else {
            tx.query_row(
                "SELECT text FROM message_body WHERE message_pk = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .flatten()
        };
        tx.execute("DELETE FROM message_fts WHERE rowid = ?1", [id])?;
        tx.execute(
            "INSERT INTO message_fts (rowid, subject, sender, recipients, body)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id,
                parsed.subject,
                names_and_emails(&[&parsed.from]),
                names_and_emails(&[&parsed.to, &parsed.cc, &parsed.bcc]),
                indexed_body.unwrap_or_default(),
            ],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Actualiza solo las marcas de un mensaje. Devuelve `false` si no existe.
    pub fn set_flags(
        &self,
        folder_id: i64,
        uid: u32,
        flags: MessageFlags,
        modseq: Option<u64>,
    ) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE message SET seen = ?3, flagged = ?4, answered = ?5, draft = ?6, deleted = ?7,
                                modseq = coalesce(?8, modseq)
             WHERE folder_id = ?1 AND uid = ?2",
            params![
                folder_id,
                uid,
                flags.seen,
                flags.flagged,
                flags.answered,
                flags.draft,
                flags.deleted,
                modseq.map(|value| value as i64),
            ],
        )?;
        Ok(changed > 0)
    }

    /// Borra los mensajes de una carpeta con esos UID (expurgados en el servidor).
    pub fn delete_messages(&mut self, folder_id: i64, uids: &[u32]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut deleted = 0;
        for uid in uids {
            let id: Option<i64> = tx
                .query_row(
                    "DELETE FROM message WHERE folder_id = ?1 AND uid = ?2 RETURNING id",
                    params![folder_id, uid],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(id) = id {
                tx.execute("DELETE FROM message_fts WHERE rowid = ?1", [id])?;
                deleted += 1;
            }
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// UID guardados de una carpeta, en orden ascendente.
    pub fn uids(&self, folder_id: i64) -> Result<Vec<u32>> {
        let mut statement = self
            .conn
            .prepare("SELECT uid FROM message WHERE folder_id = ?1 ORDER BY uid")?;
        let rows = statement.query_map([folder_id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Número de mensajes guardados de una carpeta.
    pub fn message_count(&self, folder_id: i64) -> Result<u64> {
        Ok(self.conn.query_row(
            "SELECT count(*) FROM message WHERE folder_id = ?1",
            [folder_id],
            |row| row.get::<_, i64>(0),
        )? as u64)
    }

    /// Mensajes de una carpeta, del más reciente al más antiguo.
    pub fn messages(&self, folder_id: i64, limit: u32, offset: u32) -> Result<Vec<MessageSummary>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {SUMMARY_COLUMNS} FROM message m WHERE m.folder_id = ?1
             ORDER BY coalesce(m.date, m.internal_date) DESC, m.uid DESC LIMIT ?2 OFFSET ?3"
        ))?;
        let rows = statement.query_map(params![folder_id, limit, offset], summary_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Cuerpo guardado de un mensaje: `(texto, html)`. `None` si aún no se ha descargado.
    pub fn body(&self, message_pk: i64) -> Result<Option<(Option<String>, Option<String>)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT text, html FROM message_body WHERE message_pk = ?1",
                [message_pk],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// Busca en asunto, remitente, destinatarios y cuerpo. Los resultados van
    /// del más relevante al menos relevante.
    pub fn search(&self, account_id: &str, query: &str, limit: u32) -> Result<Vec<MessageSummary>> {
        let query = fts_query(query);
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut statement = self.conn.prepare(&format!(
            "SELECT {SUMMARY_COLUMNS}
             FROM message_fts JOIN message m ON m.id = message_fts.rowid
             WHERE message_fts MATCH ?1 AND m.account_id = ?2
             ORDER BY bm25(message_fts, 5.0, 3.0, 1.0, 1.0) LIMIT ?3"
        ))?;
        let rows = statement.query_map(params![query, account_id, limit], summary_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime;

    const ACCOUNT: &str = "cuenta";

    fn fixture(name: &str) -> ParsedMessage {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../dev/mail/fixtures")
            .join(name);
        mime::parse(ACCOUNT, &std::fs::read(path).unwrap()).unwrap()
    }

    fn store_with_inbox() -> (Store, i64) {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert_account(ACCOUNT, "ana@cuelebre.test", "Ana")
            .unwrap();
        let inbox = store
            .upsert_folder(ACCOUNT, "INBOX", Some("/"), Some(FolderRole::Inbox), true)
            .unwrap();
        (store, inbox)
    }

    fn remote(uid: u32) -> RemoteState {
        RemoteState {
            uid,
            size: 100,
            ..RemoteState::default()
        }
    }

    #[test]
    fn migrations_apply_once_and_persist() {
        let dir = std::env::temp_dir().join(format!("cuelebre-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prueba.db");
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len() as u32);
            store
                .upsert_account(ACCOUNT, "ana@cuelebre.test", "Ana")
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len() as u32);
        assert!(store.folders(ACCOUNT).unwrap().is_empty());
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn newer_database_is_refused() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        assert!(matches!(
            Store::init(conn),
            Err(StoreError::TooNew { found: 999, .. })
        ));
    }

    #[test]
    fn folders_round_trip_and_update_in_place() {
        let (store, inbox) = store_with_inbox();
        let again = store
            .upsert_folder(ACCOUNT, "INBOX", Some("."), Some(FolderRole::Inbox), true)
            .unwrap();
        assert_eq!(inbox, again);
        store
            .upsert_folder(ACCOUNT, "Archivo", Some("."), None, false)
            .unwrap();
        let folders = store.folders(ACCOUNT).unwrap();
        assert_eq!(folders.len(), 2);
        assert_eq!(folders[0].path, "Archivo");
        assert!(!folders[0].selectable);
        assert_eq!(folders[1].role, Some(FolderRole::Inbox));
        assert_eq!(folders[1].delimiter.as_deref(), Some("."));
    }

    #[test]
    fn headers_first_then_body_keeps_one_row() {
        let (mut store, inbox) = store_with_inbox();
        let parsed = fixture("03-adjunto.eml");
        let id = store
            .upsert_message(ACCOUNT, inbox, &remote(7), &parsed, false)
            .unwrap();
        assert_eq!(store.body(id).unwrap(), None);
        assert!(!store.messages(inbox, 10, 0).unwrap()[0].has_body);

        let same = store
            .upsert_message(ACCOUNT, inbox, &remote(7), &parsed, true)
            .unwrap();
        assert_eq!(id, same);
        assert_eq!(store.message_count(inbox).unwrap(), 1);
        let (text, html) = store.body(id).unwrap().unwrap();
        assert!(text.unwrap().contains("Te adjunto el informe"));
        assert!(html.is_none());
        let summary = &store.messages(inbox, 10, 0).unwrap()[0];
        assert!(summary.has_body && summary.has_attachments);

        // Volver a recibir solo cabeceras no pierde el cuerpo ni su búsqueda.
        store
            .upsert_message(ACCOUNT, inbox, &remote(7), &parsed, false)
            .unwrap();
        assert!(store.body(id).unwrap().is_some());
        assert_eq!(
            store.search(ACCOUNT, "adjunto informe", 10).unwrap().len(),
            1
        );
    }

    #[test]
    fn messages_are_listed_newest_first() {
        let (mut store, inbox) = store_with_inbox();
        for (uid, name) in [
            (1, "04-hilo-1.eml"),
            (2, "06-hilo-3.eml"),
            (3, "05-hilo-2.eml"),
        ] {
            store
                .upsert_message(ACCOUNT, inbox, &remote(uid), &fixture(name), true)
                .unwrap();
        }
        let uids: Vec<u32> = store
            .messages(inbox, 10, 0)
            .unwrap()
            .iter()
            .map(|m| m.uid)
            .collect();
        assert_eq!(uids, [2, 3, 1]);
        assert_eq!(store.messages(inbox, 1, 1).unwrap()[0].uid, 3);
        assert_eq!(store.uids(inbox).unwrap(), [1, 2, 3]);
    }

    #[test]
    fn search_matches_accents_prefixes_and_senders() {
        let (mut store, inbox) = store_with_inbox();
        for (uid, name) in [
            (1, "01-texto-plano.eml"),
            (2, "02-html-alternativa.eml"),
            (3, "08-latin1.eml"),
        ] {
            store
                .upsert_message(ACCOUNT, inbox, &remote(uid), &fixture(name), true)
                .unwrap();
        }
        let subjects = |query: &str| -> Vec<u32> {
            store
                .search(ACCOUNT, query, 10)
                .unwrap()
                .iter()
                .map(|m| m.uid)
                .collect()
        };
        assert_eq!(subjects("presentacion"), [2]); // sin tilde
        assert_eq!(subjects("cumple"), [3]); // prefijo
        assert_eq!(subjects("carlos"), [2]); // remitente
        assert_eq!(subjects("reunion jueves"), [1]);
        assert!(subjects("inexistente").is_empty());
        // Los operadores de FTS5 no se interpretan ni provocan errores.
        assert!(subjects("\"reunion OR (").is_empty());
        assert!(
            store
                .search("otra-cuenta", "reunion", 10)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn flags_and_deletions() {
        let (mut store, inbox) = store_with_inbox();
        store
            .upsert_message(
                ACCOUNT,
                inbox,
                &remote(1),
                &fixture("01-texto-plano.eml"),
                true,
            )
            .unwrap();
        store
            .upsert_message(ACCOUNT, inbox, &remote(2), &fixture("10-lista.eml"), true)
            .unwrap();

        let flags = MessageFlags {
            seen: true,
            flagged: true,
            ..MessageFlags::default()
        };
        assert!(store.set_flags(inbox, 1, flags, Some(42)).unwrap());
        assert!(!store.set_flags(inbox, 99, flags, None).unwrap());
        let listed = store.messages(inbox, 10, 0).unwrap();
        assert_eq!(listed.iter().find(|m| m.uid == 1).unwrap().flags, flags);

        assert_eq!(store.delete_messages(inbox, &[1, 99]).unwrap(), 1);
        assert_eq!(store.uids(inbox).unwrap(), [2]);
        assert!(store.search(ACCOUNT, "reunion", 10).unwrap().is_empty());
    }

    #[test]
    fn uid_validity_change_discards_the_folder_contents() {
        let (mut store, inbox) = store_with_inbox();
        assert!(
            !store
                .set_folder_sync_state(inbox, 100, Some(5), Some(9))
                .unwrap()
        );
        store
            .upsert_message(
                ACCOUNT,
                inbox,
                &remote(1),
                &fixture("01-texto-plano.eml"),
                true,
            )
            .unwrap();
        assert!(
            !store
                .set_folder_sync_state(inbox, 100, Some(6), Some(10))
                .unwrap()
        );
        assert_eq!(store.message_count(inbox).unwrap(), 1);

        assert!(
            store
                .set_folder_sync_state(inbox, 200, Some(1), None)
                .unwrap()
        );
        assert_eq!(store.message_count(inbox).unwrap(), 0);
        assert!(store.search(ACCOUNT, "reunion", 10).unwrap().is_empty());
        let folder = store.folder_by_path(ACCOUNT, "INBOX").unwrap().unwrap();
        assert_eq!(
            (folder.uid_validity, folder.uid_next, folder.highest_modseq),
            (Some(200), Some(1), None)
        );
    }

    #[test]
    fn deleting_an_account_removes_everything() {
        let (mut store, inbox) = store_with_inbox();
        store
            .upsert_message(ACCOUNT, inbox, &remote(1), &fixture("03-adjunto.eml"), true)
            .unwrap();
        store.delete_account(ACCOUNT).unwrap();
        assert!(store.folders(ACCOUNT).unwrap().is_empty());
        let left: i64 = store
            .conn
            .query_row(
                "SELECT (SELECT count(*) FROM message) + (SELECT count(*) FROM attachment)
                      + (SELECT count(*) FROM message_body) + (SELECT count(*) FROM message_fts)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
    }
}
