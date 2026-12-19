// SPDX-License-Identifier: GPL-3.0-only

//! Almacenamiento local en SQLite.
//!
//! El almacén es el único dueño del fichero de base de datos (ADR 0002). El
//! esquema se crea y se actualiza con migraciones numeradas; la versión
//! aplicada se guarda en `PRAGMA user_version`.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::correspondent;
use crate::mime::ParsedMessage;
use crate::model::{Address, FolderRole, MessageFlags};
use crate::query::{self, Day, QueryError};
use rusqlite::types::Value;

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
    // 2: cola de tareas pendientes de aplicar en el servidor.
    r"
    CREATE TABLE task (
        id              INTEGER PRIMARY KEY AUTOINCREMENT,
        account_id      TEXT NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        -- Carpeta de la que salen los mensajes; si desaparece, la tarea sobra.
        folder_id       INTEGER REFERENCES folder(id) ON DELETE CASCADE,
        -- La tarea y lo necesario para deshacer su efecto local, en JSON.
        kind            TEXT NOT NULL,
        undo            TEXT NOT NULL DEFAULT '[]',
        state           TEXT NOT NULL DEFAULT 'pending'
                        CHECK (state IN ('pending', 'done', 'failed')),
        attempts        INTEGER NOT NULL DEFAULT 0,
        last_error      TEXT,
        created_at      INTEGER NOT NULL DEFAULT (unixepoch()),
        updated_at      INTEGER NOT NULL DEFAULT (unixepoch()),
        next_attempt_at INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    CREATE INDEX task_pending ON task (account_id, id) WHERE state = 'pending';
    ",
    // 3: una tarea que ya ha empezado a enviarse no se puede deshacer.
    r"
    ALTER TABLE task ADD COLUMN started INTEGER NOT NULL DEFAULT 0;
    UPDATE task SET started = 1 WHERE attempts > 0;
    ",
    // 4: borradores y personas con las que se ha cruzado correo.
    r"
    CREATE TABLE draft (
        id              INTEGER PRIMARY KEY AUTOINCREMENT,
        account_id      TEXT NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        content         TEXT NOT NULL,
        -- Versión actual, la que ya puede subir y la que está en el servidor.
        revision        INTEGER NOT NULL DEFAULT 1,
        ready_revision  INTEGER NOT NULL DEFAULT 0,
        synced_revision INTEGER NOT NULL DEFAULT 0,
        -- Message-ID de la última versión que subió.
        message_id      TEXT,
        -- Se está escribiendo ahora mismo.
        open            INTEGER NOT NULL DEFAULT 1,
        -- Enviado o descartado: falta borrarlo del servidor.
        closed          INTEGER NOT NULL DEFAULT 0,
        updated_at      INTEGER NOT NULL DEFAULT (unixepoch())
    ) STRICT;
    CREATE INDEX draft_by_account ON draft (account_id);

    -- Message-ID de las versiones que pueden estar en el servidor.
    CREATE TABLE draft_copy (
        draft_id    INTEGER NOT NULL REFERENCES draft(id) ON DELETE CASCADE,
        message_id  TEXT NOT NULL,
        UNIQUE (draft_id, message_id)
    ) STRICT;
    CREATE INDEX draft_copy_by_message_id ON draft_copy (message_id);

    CREATE TABLE draft_attachment (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        draft_id      INTEGER NOT NULL REFERENCES draft(id) ON DELETE CASCADE,
        filename      TEXT NOT NULL,
        content_type  TEXT NOT NULL,
        data          BLOB NOT NULL
    ) STRICT;
    CREATE INDEX draft_attachment_by_draft ON draft_attachment (draft_id);

    CREATE TABLE correspondent (
        id          INTEGER PRIMARY KEY,
        account_id  TEXT NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        email       TEXT NOT NULL,
        name        TEXT,
        -- Mensajes que se le han enviado y que se han recibido de esa persona.
        sent        INTEGER NOT NULL DEFAULT 0,
        received    INTEGER NOT NULL DEFAULT 0,
        last_date   INTEGER NOT NULL DEFAULT 0,
        UNIQUE (account_id, email)
    ) STRICT;
    -- Mensajes ya contados.
    CREATE TABLE correspondent_message (
        account_id  TEXT NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        stable_id   TEXT NOT NULL,
        PRIMARY KEY (account_id, stable_id)
    ) STRICT, WITHOUT ROWID;
    -- rowid = correspondent.id.
    CREATE VIRTUAL TABLE correspondent_fts USING fts5 (
        name, email,
        tokenize = 'unicode61 remove_diacritics 2'
    );
    ",
    // 5: imágenes dentro del texto de un borrador, firmas y ajustes.
    r"
    ALTER TABLE draft_attachment ADD COLUMN content_id TEXT;
    ALTER TABLE account ADD COLUMN signature TEXT NOT NULL DEFAULT '';
    CREATE TABLE setting (
        key    TEXT PRIMARY KEY,
        -- En JSON.
        value  TEXT NOT NULL
    ) STRICT;
    ",
    // 6: buscar por fecha sin leer cada mensaje entero, y conservar lo que
    // trae una búsqueda en el servidor aunque quede fuera de lo sincronizado.
    r"
    ALTER TABLE message ADD COLUMN kept INTEGER NOT NULL DEFAULT 0;
    CREATE INDEX message_for_search ON message (
        account_id, date DESC, id DESC, thread_id, folder_id,
        seen, flagged, answered, draft, deleted, has_attachments
    );
    ",
    // 7: lo que la IA calcula y conviene no pedir dos veces, y lo que cuesta.
    r"
    CREATE TABLE ai_usage (
        id           INTEGER PRIMARY KEY,
        at           INTEGER NOT NULL DEFAULT (unixepoch()),
        -- Para qué se usó: resumen, redacción, clasificación…
        feature      TEXT NOT NULL,
        endpoint     TEXT NOT NULL,
        model        TEXT NOT NULL,
        input        INTEGER NOT NULL,
        output       INTEGER NOT NULL,
        cached       INTEGER NOT NULL DEFAULT 0,
        -- En millonésimas de dólar; NULL si no se conoce el precio del modelo.
        cost_micros  INTEGER
    ) STRICT;
    CREATE INDEX ai_usage_by_time ON ai_usage (at);

    CREATE TABLE ai_summary (
        thread_id    INTEGER PRIMARY KEY REFERENCES thread(id) ON DELETE CASCADE,
        -- Cambia cuando llega un mensaje nuevo al hilo: el resumen ya no vale.
        fingerprint  TEXT NOT NULL,
        model        TEXT NOT NULL,
        text         TEXT NOT NULL,
        created_at   INTEGER NOT NULL DEFAULT (unixepoch())
    ) STRICT;

    CREATE TABLE ai_triage (
        thread_id    INTEGER PRIMARY KEY REFERENCES thread(id) ON DELETE CASCADE,
        fingerprint  TEXT NOT NULL,
        category     TEXT NOT NULL,
        priority     INTEGER NOT NULL,
        needs_reply  INTEGER NOT NULL,
        -- Resumen de una línea, tareas, fechas y datos, en JSON.
        data         TEXT NOT NULL,
        created_at   INTEGER NOT NULL DEFAULT (unixepoch())
    ) STRICT;
    CREATE INDEX ai_triage_by_category ON ai_triage (category);
    ",
    // 8: quién usa el correo además del usuario, qué hace y qué pide confirmar.
    r"
    CREATE TABLE client (
        id          INTEGER PRIMARY KEY,
        name        TEXT NOT NULL,
        -- agent o view.
        kind        TEXT NOT NULL,
        -- read, drafts, reversible o send.
        level       TEXT NOT NULL,
        -- Cuentas y carpetas permitidas, en JSON; NULL son todas.
        accounts    TEXT,
        folders     TEXT,
        -- Huella de la clave. La clave no se guarda.
        token_hash  TEXT NOT NULL UNIQUE,
        created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
        last_seen   INTEGER,
        revoked     INTEGER NOT NULL DEFAULT 0
    ) STRICT;

    -- Sin clave ajena a client: el registro sobrevive a quien lo causó.
    CREATE TABLE audit (
        id         INTEGER PRIMARY KEY,
        at         INTEGER NOT NULL DEFAULT (unixepoch()),
        client_id  INTEGER,
        client     TEXT NOT NULL,
        action     TEXT NOT NULL,
        detail     TEXT NOT NULL DEFAULT '',
        outcome    TEXT NOT NULL
    ) STRICT;
    CREATE INDEX audit_by_time ON audit (at);
    CREATE INDEX audit_by_client ON audit (client_id, id);

    CREATE TABLE approval (
        id           INTEGER PRIMARY KEY,
        at           INTEGER NOT NULL DEFAULT (unixepoch()),
        client_id    INTEGER,
        client       TEXT NOT NULL,
        action       TEXT NOT NULL,
        summary      TEXT NOT NULL,
        payload      TEXT NOT NULL,
        -- pending, approved o rejected.
        state        TEXT NOT NULL DEFAULT 'pending',
        resolved_at  INTEGER
    ) STRICT;
    CREATE INDEX approval_pending ON approval (id) WHERE state = 'pending';
    ",
    // 9: trozos de los mensajes con su vector, para buscar por significado.
    // Van por `stable_id`: las copias de un mensaje en varias carpetas
    // comparten trozos. Un vector vacío marca un mensaje que no se indexa.
    "
    CREATE TABLE passage (
        id          INTEGER PRIMARY KEY,
        account_id  TEXT NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        stable_id   TEXT NOT NULL,
        seq         INTEGER NOT NULL,
        model       TEXT NOT NULL,
        text        TEXT NOT NULL,
        vector      BLOB NOT NULL,
        UNIQUE (account_id, stable_id, seq)
    ) STRICT;
    CREATE INDEX passage_by_model ON passage (account_id, model);
    ",
    // 10: Views instaladas, sus versiones y los datos que guarda cada una.
    "
    CREATE TABLE view (
        id          INTEGER PRIMARY KEY,
        manifest    TEXT NOT NULL,
        source      TEXT NOT NULL,
        origin      TEXT NOT NULL DEFAULT 'own',
        granted     TEXT NOT NULL DEFAULT '[]',
        pinned      INTEGER NOT NULL DEFAULT 0,
        badge       TEXT,
        client_id   INTEGER REFERENCES client(id) ON DELETE SET NULL,
        created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
        updated_at  INTEGER NOT NULL DEFAULT (unixepoch())
    ) STRICT;
    CREATE TABLE view_revision (
        id        INTEGER PRIMARY KEY,
        view_id   INTEGER NOT NULL REFERENCES view(id) ON DELETE CASCADE,
        at        INTEGER NOT NULL DEFAULT (unixepoch()),
        manifest  TEXT NOT NULL,
        source    TEXT NOT NULL,
        note      TEXT NOT NULL DEFAULT ''
    ) STRICT;
    CREATE INDEX view_revision_by_view ON view_revision (view_id, id);
    CREATE TABLE view_data (
        view_id  INTEGER NOT NULL REFERENCES view(id) ON DELETE CASCADE,
        key      TEXT NOT NULL,
        value    TEXT NOT NULL,
        PRIMARY KEY (view_id, key)
    ) STRICT;
    ",
    // 11: lo hablado con el constructor al hacer cada View, para retomarlo.
    "
    ALTER TABLE view ADD COLUMN chat TEXT NOT NULL DEFAULT '[]';
    ",
    // 12: las piezas del resumen (lo que toca, lo que dice cada uno, los datos), en JSON.
    "
    ALTER TABLE ai_summary ADD COLUMN parts TEXT;
    ",
];

/// Migración tras la que hay que contar a las personas del correo ya guardado.
const COUNT_CORRESPONDENTS: usize = 4;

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
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Query(#[from] QueryError),
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Una cuenta tal como se guarda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub email: String,
    pub display_name: String,
    /// Tipo de cuenta: `imap`, `gmail`…
    pub provider: String,
    /// Ajustes de conexión en JSON, sin secretos.
    pub settings: String,
    /// Firma en HTML, con el formato que admite el redactor; vacía si no hay.
    pub signature: String,
}

const ACCOUNT_COLUMNS: &str = "id, email, display_name, provider, settings, signature";

fn account_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: row.get(0)?,
        email: row.get(1)?,
        display_name: row.get(2)?,
        provider: row.get(3)?,
        settings: row.get(4)?,
        signature: row.get(5)?,
    })
}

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

/// Un adjunto tal como se guarda: solo sus datos, no su contenido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredAttachment {
    /// Posición de la parte dentro del mensaje, para pedir su contenido.
    pub part_index: u32,
    pub filename: Option<String>,
    pub content_type: String,
    pub size: u64,
    /// Con qué nombre (`cid:`) se refiere a él el texto, si lo hace.
    pub content_id: Option<String>,
    pub inline: bool,
}

/// Un mensaje recién llegado, para avisar de él.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
    pub account_id: String,
    pub folder_id: i64,
    pub thread_id: i64,
    pub uid: u32,
    pub from: Vec<Address>,
    pub subject: String,
    pub snippet: String,
}

/// Un mensaje completo para leerlo: resumen, destinatarios, adjuntos y cuerpo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageDetail {
    pub summary: MessageSummary,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    /// A quién pidió el remitente que se responda; vacío si no lo indicó.
    pub reply_to: Vec<Address>,
    pub attachments: Vec<StoredAttachment>,
    pub text: Option<String>,
    pub html: Option<String>,
}

/// Dónde está un mensaje en el servidor y qué adjuntos trae.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageSource {
    pub account_id: String,
    pub folder_path: String,
    pub uid: u32,
    pub stable_id: String,
    pub attachments: Vec<StoredAttachment>,
}

/// Lo que hace falta de un mensaje para responderlo dentro de su hilo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyContext {
    pub account_id: String,
    /// `Message-ID` del mensaje, sin `<` ni `>`. Falta en mensajes mal formados.
    pub message_id: Option<String>,
    /// Cadena de referencias para la respuesta: las del mensaje y, al final, él mismo.
    pub references: Vec<String>,
    /// A quién pidió el remitente que se responda; vacío si no lo indicó.
    pub reply_to: Vec<Address>,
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
pub(crate) fn fts_query(input: &str) -> String {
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

/// Principio y fin de lo encontrado en los textos de [`Found`].
pub const MARK_START: char = '\u{2}';
pub const MARK_END: char = '\u{3}';

/// Un hilo encontrado en una búsqueda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub thread: ThreadSummary,
    /// Asunto del mensaje encontrado, con las palabras buscadas marcadas, si
    /// alguna está en él.
    pub subject: Option<String>,
    /// Trozo del cuerpo con las palabras buscadas marcadas.
    pub excerpt: Option<String>,
    /// Si se ha encontrado por lo que dice y no solo por sus palabras, el
    /// pasaje que más se parece a lo buscado.
    pub meaning: Option<String>,
}

/// Fila resumida de un hilo, para la lista de conversaciones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadSummary {
    pub id: i64,
    /// Asunto del primer mensaje, sin prefijos de respuesta o reenvío.
    pub subject: String,
    /// Extracto del mensaje más reciente.
    pub snippet: String,
    pub first_date: Option<i64>,
    pub last_date: Option<i64>,
    pub message_count: u32,
    pub unread_count: u32,
    pub flagged_count: u32,
    pub attachment_count: u32,
}

const THREAD_COLUMNS: &str = "t.id, t.subject, t.snippet, t.first_date, t.last_date, \
     t.message_count, t.unread_count, t.flagged_count, t.attachment_count";

fn thread_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadSummary> {
    Ok(ThreadSummary {
        id: row.get(0)?,
        subject: row.get(1)?,
        snippet: row.get(2)?,
        first_date: row.get(3)?,
        last_date: row.get(4)?,
        message_count: row.get(5)?,
        unread_count: row.get(6)?,
        flagged_count: row.get(7)?,
        attachment_count: row.get(8)?,
    })
}

/// Quita los prefijos de respuesta y reenvío: «Re: RV: Fwd: asunto» → «asunto».
pub fn base_subject(subject: &str) -> &str {
    const PREFIXES: [&str; 7] = ["re", "rv", "fw", "fwd", "aw", "tr", "res"];
    let mut rest = subject.trim();
    loop {
        let Some((prefix, tail)) = rest.split_once(':') else {
            return rest;
        };
        // Admite contadores como «Re[2]:».
        let word = prefix.split('[').next().unwrap_or_default().trim();
        if !PREFIXES
            .iter()
            .any(|known| word.eq_ignore_ascii_case(known))
        {
            return rest;
        }
        rest = tail.trim_start();
    }
}

/// Coloca un mensaje en su hilo y devuelve el identificador del hilo.
///
/// Dos mensajes van al mismo hilo si uno cita al otro en `References` o
/// `In-Reply-To`, si ambos citan a un mismo mensaje (aunque ese mensaje no haya
/// llegado todavía), o si son copias del mismo mensaje en carpetas distintas. No
/// se agrupa por asunto. Si el mensaje une hilos que estaban separados (por
/// ejemplo, llega el mensaje original después de sus respuestas), se fusionan.
pub(crate) fn assign_thread(
    conn: &Connection,
    account_id: &str,
    message_pk: i64,
    stable_id: &str,
    message_id: Option<&str>,
) -> Result<i64> {
    let mut related: Vec<i64> = {
        let mut statement = conn.prepare_cached(
            // CROSS JOIN fija el orden de las tablas: sin él, SQLite empieza por
            // recorrer todos los mensajes de la cuenta en cada inserción.
            "SELECT thread_id FROM message WHERE id = ?2 AND thread_id IS NOT NULL
             UNION
             SELECT thread_id FROM message
              WHERE stable_id = ?3 AND account_id = ?1 AND thread_id IS NOT NULL
             UNION
             SELECT m.thread_id FROM message_reference r
              CROSS JOIN message m
              WHERE r.message_pk = ?2 AND m.account_id = ?1 AND m.message_id = r.referenced
                AND m.thread_id IS NOT NULL
             UNION
             SELECT m.thread_id FROM message_reference r
              CROSS JOIN message m
              WHERE r.referenced = ?4 AND m.id = r.message_pk AND m.account_id = ?1
                AND m.thread_id IS NOT NULL
             UNION
             SELECT m.thread_id FROM message_reference mine
              CROSS JOIN message_reference theirs
              CROSS JOIN message m
              WHERE mine.message_pk = ?2 AND theirs.referenced = mine.referenced
                AND m.id = theirs.message_pk AND m.account_id = ?1
                AND m.thread_id IS NOT NULL",
        )?;
        let rows = statement.query_map(
            params![account_id, message_pk, stable_id, message_id],
            |row| row.get(0),
        )?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    related.sort_unstable();

    let thread_id = match related.first() {
        Some(&oldest) => oldest,
        None => conn.query_row(
            "INSERT INTO thread (account_id) VALUES (?1) RETURNING id",
            [account_id],
            |row| row.get(0),
        )?,
    };
    conn.prepare_cached("UPDATE message SET thread_id = ?1 WHERE id = ?2")?
        .execute(params![thread_id, message_pk])?;
    for &other in related.iter().skip(1) {
        conn.execute(
            "UPDATE message SET thread_id = ?1 WHERE thread_id = ?2",
            [thread_id, other],
        )?;
        conn.execute("DELETE FROM thread WHERE id = ?1", [other])?;
    }
    refresh_thread(conn, thread_id)?;
    Ok(thread_id)
}

/// Recalcula los datos resumidos de un hilo, o lo borra si se ha quedado vacío.
///
/// Las copias de un mismo mensaje en varias carpetas cuentan una sola vez. Un
/// borrador no cambia la fecha ni el extracto de una conversación: escribir una
/// respuesta no debe subirla al principio de la lista.
fn refresh_thread(conn: &Connection, thread_id: i64) -> Result<()> {
    let first_subject: Option<String> = conn
        .prepare_cached(
            "SELECT subject FROM message WHERE thread_id = ?1
             ORDER BY coalesce(date, internal_date), id LIMIT 1",
        )?
        .query_row([thread_id], |row| row.get(0))
        .optional()?;
    let Some(first_subject) = first_subject else {
        conn.execute("DELETE FROM thread WHERE id = ?1", [thread_id])?;
        return Ok(());
    };
    conn.prepare_cached(
        "UPDATE thread SET
             subject = ?2,
             snippet = coalesce((SELECT snippet FROM message WHERE thread_id = ?1
                                 ORDER BY draft, coalesce(date, internal_date) DESC, id DESC LIMIT 1), ''),
             (first_date, last_date, message_count, unread_count, flagged_count, attachment_count) = (
                 SELECT min(coalesce(date, internal_date)),
                        coalesce(max(CASE WHEN draft = 0 THEN coalesce(date, internal_date) END),
                                 max(coalesce(date, internal_date))),
                        count(DISTINCT stable_id),
                        count(DISTINCT CASE WHEN seen = 0 THEN stable_id END),
                        count(DISTINCT CASE WHEN flagged = 1 THEN stable_id END),
                        count(DISTINCT CASE WHEN has_attachments = 1 THEN stable_id END)
                 FROM message WHERE thread_id = ?1)
         WHERE id = ?1",
    )?
    .execute(params![thread_id, base_subject(&first_subject)])?;
    Ok(())
}

/// Hilos con algún mensaje en una carpeta: hay que recalcularlos si se vacía.
fn threads_in_folder(conn: &Connection, folder_id: i64) -> Result<Vec<i64>> {
    let mut statement = conn.prepare(
        "SELECT DISTINCT thread_id FROM message WHERE folder_id = ?1 AND thread_id IS NOT NULL",
    )?;
    let rows = statement.query_map([folder_id], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Actualiza las marcas de un mensaje dentro de la conexión o transacción dada.
pub(crate) fn set_flags_in(
    conn: &Connection,
    folder_id: i64,
    uid: u32,
    flags: MessageFlags,
    modseq: Option<u64>,
) -> Result<bool> {
    let thread_id: Option<Option<i64>> = conn
        .query_row(
            "UPDATE message SET seen = ?3, flagged = ?4, answered = ?5, draft = ?6, deleted = ?7,
                                modseq = coalesce(?8, modseq)
             WHERE folder_id = ?1 AND uid = ?2 RETURNING thread_id",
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
            |row| row.get(0),
        )
        .optional()?;
    if let Some(Some(thread_id)) = thread_id {
        refresh_thread(conn, thread_id)?;
    }
    Ok(thread_id.is_some())
}

/// Borra mensajes de una carpeta dentro de la conexión o transacción dada.
pub(crate) fn delete_messages_in(conn: &Connection, folder_id: i64, uids: &[u32]) -> Result<usize> {
    let mut deleted = 0;
    let mut threads: Vec<i64> = Vec::new();
    for uid in uids {
        let row: Option<(i64, Option<i64>)> = conn
            .query_row(
                "DELETE FROM message WHERE folder_id = ?1 AND uid = ?2
                     RETURNING id, thread_id",
                params![folder_id, uid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((id, thread_id)) = row {
            conn.execute("DELETE FROM message_fts WHERE rowid = ?1", [id])?;
            threads.extend(thread_id);
            deleted += 1;
        }
    }
    threads.sort_unstable();
    threads.dedup();
    for thread_id in threads {
        refresh_thread(conn, thread_id)?;
    }
    Ok(deleted)
}

/// Almacén local. Una instancia equivale a una conexión de escritura.
pub struct Store {
    pub(crate) conn: Connection,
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
            if index + 1 == COUNT_CORRESPONDENTS {
                correspondent::count_stored(&tx)?;
            }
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

    /// Guarda el proveedor y los ajustes de conexión de una cuenta (JSON).
    ///
    /// Los ajustes no contienen secretos: contraseñas y testigos van al
    /// llavero del sistema.
    pub fn set_account_settings(&self, id: &str, provider: &str, settings: &str) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE account SET provider = ?2, settings = ?3 WHERE id = ?1",
            params![id, provider, settings],
        )? > 0)
    }

    /// Cambia el nombre del remitente y la firma de una cuenta.
    pub fn set_account_identity(
        &self,
        id: &str,
        display_name: &str,
        signature: &str,
    ) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE account SET display_name = ?2, signature = ?3 WHERE id = ?1",
            params![id, display_name, signature],
        )? > 0)
    }

    /// Todos los ajustes guardados, por nombre y en JSON.
    pub fn settings(&self) -> Result<Vec<(String, serde_json::Value)>> {
        let mut statement = self
            .conn
            .prepare("SELECT key, value FROM setting ORDER BY key")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        // Un valor ilegible equivale a no tenerlo: se usará el de serie.
        Ok(rows
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter_map(|(key, value)| Some((key, serde_json::from_str(&value).ok()?)))
            .collect())
    }

    /// Un ajuste. `None` si no se ha cambiado nunca.
    pub fn setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let value: Option<String> = self
            .conn
            .query_row("SELECT value FROM setting WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(value.and_then(|value| serde_json::from_str(&value).ok()))
    }

    pub fn set_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        self.conn.execute(
            "INSERT INTO setting (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = ?2",
            params![key, value.to_string()],
        )?;
        Ok(())
    }

    /// Una cuenta por su identificador.
    pub fn account(&self, id: &str) -> Result<Option<Account>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {ACCOUNT_COLUMNS} FROM account WHERE id = ?1"),
                [id],
                account_from_row,
            )
            .optional()?)
    }

    /// Último mensaje guardado de una cuenta. `None` si aún no tiene ninguno.
    pub fn last_message(&self, account_id: &str) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT max(id) FROM message WHERE account_id = ?1",
            [account_id],
            |row| row.get(0),
        )?)
    }

    /// Mensajes sin leer de la bandeja de entrada guardados después de `after`
    /// y recibidos en las últimas 24 horas, del más antiguo al más reciente.
    ///
    /// El límite de tiempo evita avisar de correo viejo cuando se descarga más
    /// historial o se vuelve a crear una carpeta.
    pub fn arrivals(&self, account_id: &str, after: i64) -> Result<Vec<Arrival>> {
        let mut statement = self.conn.prepare(
            "SELECT m.folder_id, m.thread_id, m.uid, m.from_json, m.subject, m.snippet
             FROM message m JOIN folder f ON f.id = m.folder_id
             WHERE m.account_id = ?1 AND m.id > ?2 AND f.role = 'inbox'
               AND m.seen = 0 AND m.draft = 0 AND m.deleted = 0
               AND coalesce(m.internal_date, m.date) > unixepoch() - 86400
               AND m.thread_id IS NOT NULL
             ORDER BY m.id",
        )?;
        let rows = statement.query_map(params![account_id, after], |row| {
            Ok(Arrival {
                account_id: account_id.to_owned(),
                folder_id: row.get(0)?,
                thread_id: row.get(1)?,
                uid: row.get(2)?,
                from: serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or_default(),
                subject: row.get(4)?,
                snippet: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Carpeta a la que se archiva: la de archivo o, si no hay (Gmail), la de
    /// todo el correo.
    pub fn archive_folder(&self, account_id: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM folder WHERE account_id = ?1 AND role IN ('archive', 'all')
                 ORDER BY role = 'archive' DESC LIMIT 1",
                [account_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Todas las cuentas, por orden de creación.
    pub fn accounts(&self) -> Result<Vec<Account>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {ACCOUNT_COLUMNS} FROM account ORDER BY created_at, id"
        ))?;
        let rows = statement.query_map([], account_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Borra la cuenta y todo lo que cuelga de ella.
    pub fn delete_account(&mut self, id: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM message_fts WHERE rowid IN (SELECT id FROM message WHERE account_id = ?1)",
            [id],
        )?;
        tx.execute(
            "DELETE FROM correspondent_fts
             WHERE rowid IN (SELECT id FROM correspondent WHERE account_id = ?1)",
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

    /// Una carpeta por su identificador.
    pub fn folder(&self, folder_id: i64) -> Result<Option<Folder>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {FOLDER_COLUMNS} FROM folder WHERE id = ?1"),
                [folder_id],
                folder_from_row,
            )
            .optional()?)
    }

    /// Una carpeta por su ruta en el servidor.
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
        let threads = threads_in_folder(&tx, folder_id)?;
        tx.execute("DELETE FROM folder WHERE id = ?1", [folder_id])?;
        for thread_id in threads {
            refresh_thread(&tx, thread_id)?;
        }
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
            let threads = threads_in_folder(&tx, folder_id)?;
            tx.execute("DELETE FROM message WHERE folder_id = ?1", [folder_id])?;
            // Las tareas pendientes apuntaban a UID que ya no valen.
            tx.execute(
                "UPDATE task SET state = 'failed', updated_at = unixepoch(), undo = '[]',
                        last_error = 'la carpeta cambió en el servidor antes de aplicar la tarea'
                 WHERE folder_id = ?1 AND state = 'pending'",
                [folder_id],
            )?;
            for thread_id in threads {
                refresh_thread(&tx, thread_id)?;
            }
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
        assign_thread(
            &tx,
            account_id,
            id,
            &parsed.stable_id,
            parsed.message_id.as_deref(),
        )?;
        // Ni los borradores ni lo que hay en spam o en la papelera dicen con
        // quién se escribe el usuario.
        let counts: bool = !remote.flags.draft
            && tx.query_row(
                "SELECT coalesce(role, '') NOT IN ('junk', 'trash', 'drafts')
                 FROM folder WHERE id = ?1",
                [folder_id],
                |row| row.get(0),
            )?;
        if counts {
            correspondent::count(
                &tx,
                &correspondent::Seen {
                    account_id,
                    stable_id: &parsed.stable_id,
                    date: parsed.date.or(remote.internal_date),
                    from: &parsed.from,
                    to: &parsed.to,
                    cc: &parsed.cc,
                    bcc: &parsed.bcc,
                    is_list: parsed.is_list,
                },
            )?;
        }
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
        set_flags_in(&self.conn, folder_id, uid, flags, modseq)
    }

    /// Marcas guardadas de un mensaje. `None` si no existe.
    pub fn flags(&self, folder_id: i64, uid: u32) -> Result<Option<MessageFlags>> {
        Ok(self
            .conn
            .query_row(
                "SELECT seen, flagged, answered, draft, deleted FROM message
                 WHERE folder_id = ?1 AND uid = ?2",
                params![folder_id, uid],
                |row| {
                    Ok(MessageFlags {
                        seen: row.get(0)?,
                        flagged: row.get(1)?,
                        answered: row.get(2)?,
                        draft: row.get(3)?,
                        deleted: row.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// Borra los mensajes de una carpeta con esos UID (expurgados en el servidor).
    pub fn delete_messages(&mut self, folder_id: i64, uids: &[u32]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let deleted = delete_messages_in(&tx, folder_id, uids)?;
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

    /// Hilos de una cuenta, del más reciente al más antiguo. Con `folder_id`,
    /// solo los que tienen algún mensaje en esa carpeta.
    pub fn threads(
        &self,
        account_id: &str,
        folder_id: Option<i64>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<ThreadSummary>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {THREAD_COLUMNS} FROM thread t
             WHERE t.account_id = ?1
               AND (?2 IS NULL OR EXISTS (
                       SELECT 1 FROM message m WHERE m.thread_id = t.id AND m.folder_id = ?2))
             ORDER BY t.last_date DESC, t.id DESC LIMIT ?3 OFFSET ?4"
        ))?;
        let rows = statement.query_map(
            params![account_id, folder_id, limit, offset],
            thread_from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Mensajes de un hilo, del más antiguo al más reciente. Incluye todas las
    /// copias si un mensaje está en varias carpetas.
    pub fn thread_messages(&self, thread_id: i64) -> Result<Vec<MessageSummary>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {SUMMARY_COLUMNS} FROM message m WHERE m.thread_id = ?1
             ORDER BY coalesce(m.date, m.internal_date), m.id"
        ))?;
        let rows = statement.query_map([thread_id], summary_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Mensajes de un hilo listos para leer, del más antiguo al más reciente.
    ///
    /// Un mensaje que está en varias carpetas aparece una sola vez. Se elige
    /// la copia de `prefer_folder` si la hay, para que las acciones del usuario
    /// se apliquen en la carpeta que está mirando.
    ///
    /// Lo que está en la papelera o en el correo no deseado no se mezcla con el
    /// resto: solo sale si se mira justo esa carpeta o si el hilo no tiene nada
    /// más. Así, eliminar un mensaje suelto lo quita de la conversación.
    pub fn thread_details(
        &self,
        thread_id: i64,
        prefer_folder: Option<i64>,
    ) -> Result<Vec<MessageDetail>> {
        let apart: Vec<i64> = {
            let mut statement = self.conn.prepare(
                "SELECT DISTINCT f.id FROM message m JOIN folder f ON f.id = m.folder_id
                 WHERE m.thread_id = ?1 AND f.role IN (?2, ?3)",
            )?;
            let rows = statement.query_map(
                params![
                    thread_id,
                    FolderRole::Trash.as_str(),
                    FolderRole::Junk.as_str()
                ],
                |row| row.get(0),
            )?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut chosen: Vec<MessageSummary> = Vec::new();
        for message in self.thread_messages(thread_id)? {
            match chosen
                .iter_mut()
                .find(|other| other.stable_id == message.stable_id)
            {
                Some(other) if Some(message.folder_id) == prefer_folder => *other = message,
                // Entre dos copias, la que no está en la papelera.
                Some(other)
                    if Some(other.folder_id) != prefer_folder
                        && apart.contains(&other.folder_id)
                        && !apart.contains(&message.folder_id) =>
                {
                    *other = message;
                }
                Some(_) => {}
                None => chosen.push(message),
            }
        }
        let looking_there = prefer_folder.is_some_and(|folder| apart.contains(&folder));
        if !looking_there
            && chosen
                .iter()
                .any(|message| !apart.contains(&message.folder_id))
        {
            chosen.retain(|message| !apart.contains(&message.folder_id));
        }
        let mut details = Vec::with_capacity(chosen.len());
        for summary in chosen {
            let (to_json, cc_json, reply_to_json): (String, String, String) = self.conn.query_row(
                "SELECT to_json, cc_json, reply_to_json FROM message WHERE id = ?1",
                [summary.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            let attachments = self.attachments(summary.id)?;
            let (text, html) = self.body(summary.id)?.unwrap_or_default();
            details.push(MessageDetail {
                to: serde_json::from_str(&to_json).unwrap_or_default(),
                cc: serde_json::from_str(&cc_json).unwrap_or_default(),
                reply_to: serde_json::from_str(&reply_to_json).unwrap_or_default(),
                attachments,
                text,
                html,
                summary,
            });
        }
        Ok(details)
    }

    fn attachments(&self, message_pk: i64) -> Result<Vec<StoredAttachment>> {
        let mut statement = self.conn.prepare(
            "SELECT part_index, filename, content_type, size, inline, content_id FROM attachment
             WHERE message_pk = ?1 ORDER BY part_index",
        )?;
        let attachments = statement
            .query_map([message_pk], |row| {
                Ok(StoredAttachment {
                    part_index: row.get(0)?,
                    filename: row.get(1)?,
                    content_type: row.get(2)?,
                    size: row.get::<_, i64>(3)? as u64,
                    inline: row.get(4)?,
                    content_id: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(attachments)
    }

    /// Dónde pedir un mensaje al servidor, o `None` si ya no existe aquí.
    pub fn message_source(&self, message_pk: i64) -> Result<Option<MessageSource>> {
        let found = self
            .conn
            .query_row(
                "SELECT m.account_id, f.path, m.uid, m.stable_id
                 FROM message m JOIN folder f ON f.id = m.folder_id WHERE m.id = ?1",
                [message_pk],
                |row| {
                    Ok(MessageSource {
                        account_id: row.get(0)?,
                        folder_path: row.get(1)?,
                        uid: row.get(2)?,
                        stable_id: row.get(3)?,
                        attachments: Vec::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut source) = found else {
            return Ok(None);
        };
        source.attachments = self.attachments(message_pk)?;
        Ok(Some(source))
    }

    /// Datos para responder a un mensaje, o `None` si ya no existe.
    pub fn reply_context(&self, message_pk: i64) -> Result<Option<ReplyContext>> {
        let found = self
            .conn
            .query_row(
                "SELECT account_id, message_id, reply_to_json FROM message WHERE id = ?1",
                [message_pk],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        let Some((account_id, message_id, reply_to)) = found else {
            return Ok(None);
        };
        let mut references: Vec<String> = self
            .conn
            .prepare(
                "SELECT referenced FROM message_reference WHERE message_pk = ?1 ORDER BY position",
            )?
            .query_map([message_pk], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if let Some(id) = &message_id
            && !references.contains(id)
        {
            references.push(id.clone());
        }
        Ok(Some(ReplyContext {
            account_id,
            message_id,
            references,
            reply_to: serde_json::from_str(&reply_to).unwrap_or_default(),
        }))
    }

    /// Quienes han escrito en un hilo, sin repetir, por orden de aparición.
    pub fn thread_participants(&self, thread_id: i64) -> Result<Vec<Address>> {
        self.thread_addresses(thread_id, "from_json")
    }

    /// A quienes se ha escrito en un hilo (campo «Para»), sin repetir.
    pub fn thread_recipients(&self, thread_id: i64) -> Result<Vec<Address>> {
        self.thread_addresses(thread_id, "to_json")
    }

    fn thread_addresses(&self, thread_id: i64, column: &'static str) -> Result<Vec<Address>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {column} FROM message WHERE thread_id = ?1
             ORDER BY coalesce(date, internal_date), id"
        ))?;
        let rows = statement.query_map([thread_id], |row| row.get::<_, String>(0))?;
        let mut participants: Vec<Address> = Vec::new();
        for row in rows {
            let senders: Vec<Address> = serde_json::from_str(&row?).unwrap_or_default();
            for sender in senders {
                if !participants
                    .iter()
                    .any(|known| known.email.eq_ignore_ascii_case(&sender.email))
                {
                    participants.push(sender);
                }
            }
        }
        Ok(participants)
    }

    /// Mensajes de una carpeta: `(total, sin leer)`.
    pub fn folder_counts(&self, folder_id: i64) -> Result<(u64, u64)> {
        Ok(self.conn.query_row(
            "SELECT count(*), coalesce(sum(seen = 0), 0) FROM message WHERE folder_id = ?1",
            [folder_id],
            |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)? as u64)),
        )?)
    }

    /// El día de hoy en la hora del equipo, para las fechas de las búsquedas.
    pub fn today(&self) -> Result<Day> {
        let (year, month, day) = self.conn.query_row(
            "SELECT CAST(strftime('%Y', 'now', 'localtime') AS INTEGER),
                    CAST(strftime('%m', 'now', 'localtime') AS INTEGER),
                    CAST(strftime('%d', 'now', 'localtime') AS INTEGER)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        Ok(Day { year, month, day })
    }

    /// Hilos con algún mensaje que cumpla la consulta, del más reciente al más
    /// antiguo, con lo encontrado marcado entre [`MARK_START`] y [`MARK_END`].
    ///
    /// La consulta admite filtros como `from:bea is:unread`: véase [`query`].
    pub fn search_threads(&self, account_id: &str, query: &str, limit: u32) -> Result<Vec<Found>> {
        let Some(query) = query::parse(query, self.today()?)? else {
            return Ok(Vec::new());
        };
        let sql = query::sql(&query);
        let mut statement = self.conn.prepare(&format!(
            "SELECT m.thread_id, m.id
             FROM message m INDEXED BY message_for_search JOIN folder f ON f.id = m.folder_id
             WHERE m.account_id = ? AND m.thread_id IS NOT NULL AND m.deleted = 0 AND {}
             ORDER BY m.date DESC, m.id DESC",
            sql.condition
        ))?;
        let params = std::iter::once(Value::from(account_id.to_owned())).chain(sql.params);
        let mut rows = statement.query(rusqlite::params_from_iter(params))?;
        // Se recorre el índice por fecha y se deja de leer al llenar la página.
        // Varios mensajes pueden ser del mismo hilo: se queda el más reciente.
        let mut hits: Vec<(i64, i64)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        while hits.len() < limit as usize
            && let Some(row) = rows.next()?
        {
            let thread: i64 = row.get(0)?;
            if seen.insert(thread) {
                hits.push((thread, row.get(1)?));
            }
        }
        let mut found = Vec::with_capacity(hits.len());
        for (thread_id, message_id) in hits {
            let thread = self
                .conn
                .query_row(
                    &format!("SELECT {THREAD_COLUMNS} FROM thread t WHERE t.id = ?1"),
                    [thread_id],
                    thread_from_row,
                )
                .optional()?;
            let Some(thread) = thread else { continue };
            let marked = match &sql.highlight {
                Some(highlight) => self
                    .conn
                    .query_row(
                        "SELECT highlight(message_fts, 0, char(2), char(3)),
                                snippet(message_fts, 3, char(2), char(3), '…', 24)
                         FROM message_fts WHERE rowid = ?1 AND message_fts MATCH ?2",
                        params![message_id, highlight],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                    )
                    .optional()?,
                None => None,
            };
            let has_mark = |text: &String| text.contains(MARK_START);
            let (subject, excerpt) = marked.unzip();
            found.push(Found {
                thread,
                subject: subject.filter(has_mark),
                excerpt: excerpt
                    .filter(has_mark)
                    .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")),
                meaning: None,
            });
        }
        Ok(found)
    }

    /// El resumen de un hilo por su identificador.
    pub(crate) fn thread_summary(&self, thread_id: i64) -> Result<Option<ThreadSummary>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {THREAD_COLUMNS} FROM thread t WHERE t.id = ?1"),
                [thread_id],
                thread_from_row,
            )
            .optional()?)
    }

    /// Marca mensajes para conservarlos aunque la sincronización solo siga
    /// los más recientes de su carpeta.
    pub fn keep_messages(&self, folder_id: i64, uids: &[u32]) -> Result<()> {
        let mut statement = self
            .conn
            .prepare("UPDATE message SET kept = 1 WHERE folder_id = ?1 AND uid = ?2")?;
        for uid in uids {
            statement.execute(params![folder_id, uid])?;
        }
        Ok(())
    }

    /// Mensajes de una carpeta marcados con [`Store::keep_messages`].
    pub fn kept_uids(&self, folder_id: i64) -> Result<Vec<u32>> {
        let mut statement = self
            .conn
            .prepare("SELECT uid FROM message WHERE folder_id = ?1 AND kept = 1 ORDER BY uid")?;
        let rows = statement.query_map([folder_id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// De estos UID de una carpeta, los que aún no están guardados.
    pub fn missing_uids(&self, folder_id: i64, uids: &[u32]) -> Result<Vec<u32>> {
        let known: std::collections::HashSet<u32> = self.uids(folder_id)?.into_iter().collect();
        Ok(uids
            .iter()
            .copied()
            .filter(|uid| !known.contains(uid))
            .collect())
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
        let Some(query) = query::parse(query, self.today()?)? else {
            return Ok(Vec::new());
        };
        let sql = query::sql(&query);
        let mut statement = self.conn.prepare(&format!(
            "SELECT {SUMMARY_COLUMNS} FROM message m JOIN folder f ON f.id = m.folder_id
             WHERE m.account_id = ? AND m.deleted = 0 AND {}
             ORDER BY m.date DESC, m.id DESC LIMIT {limit}",
            sql.condition
        ))?;
        let params = std::iter::once(Value::from(account_id.to_owned())).chain(sql.params);
        let rows = statement.query_map(rusqlite::params_from_iter(params), summary_from_row)?;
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
    fn arrivals_are_recent_unread_inbox_messages() {
        let mut store = Store::open_in_memory().unwrap();
        store.upsert_account("a", "a@cuelebre.test", "").unwrap();
        let inbox = store
            .upsert_folder("a", "INBOX", Some("/"), Some(FolderRole::Inbox), true)
            .unwrap();
        let archive = store
            .upsert_folder("a", "Archivo", Some("/"), Some(FolderRole::Archive), true)
            .unwrap();
        assert_eq!(store.last_message("a").unwrap(), None);
        assert_eq!(store.archive_folder("a").unwrap(), Some(archive));

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let mut add = |folder: i64, uid: u32, received: i64, seen: bool| {
            let raw = format!(
                "From: Bea <bea@cuelebre.test>\r\nMessage-ID: <m{folder}-{uid}@x>\r\n\
                 Subject: Mensaje {uid}\r\n\r\nhola\r\n"
            );
            let parsed = mime::parse("a", raw.as_bytes()).unwrap();
            let state = RemoteState {
                uid,
                flags: MessageFlags {
                    seen,
                    ..MessageFlags::default()
                },
                modseq: None,
                internal_date: Some(received),
                size: raw.len() as u64,
            };
            store
                .upsert_message("a", folder, &state, &parsed, true)
                .unwrap();
        };
        add(inbox, 1, now, false);
        let first = 1;
        add(inbox, 2, now, false);
        add(inbox, 3, now, true);
        add(inbox, 4, now - 3 * 86400, false);
        add(archive, 1, now, false);
        let found = store.arrivals("a", first).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].uid, &*found[0].subject), (2, "Mensaje 2"));
        assert_eq!(store.last_message("a").unwrap(), Some(5));
    }

    #[test]
    fn settings_and_identity_are_kept() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.setting("undoSend").unwrap(), None);
        store
            .set_setting("undoSend", &serde_json::json!(10))
            .unwrap();
        store
            .set_setting("undoSend", &serde_json::json!(20))
            .unwrap();
        assert_eq!(
            store.settings().unwrap(),
            [("undoSend".to_owned(), serde_json::json!(20))]
        );
        store.upsert_account("a", "a@cuelebre.test", "").unwrap();
        assert!(
            store
                .set_account_identity("a", "Ana Prieto", "<p>Ana</p>")
                .unwrap()
        );
        let account = store.account("a").unwrap().unwrap();
        assert_eq!(account.display_name, "Ana Prieto");
        assert_eq!(account.signature, "<p>Ana</p>");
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

    #[test]
    fn message_source_says_where_to_fetch_and_what_it_carries() {
        let (mut store, inbox) = store_with_inbox();
        let parsed = fixture("03-adjunto.eml");
        let id = store
            .upsert_message(ACCOUNT, inbox, &remote(9), &parsed, true)
            .unwrap();
        let source = store.message_source(id).unwrap().unwrap();
        assert_eq!(source.account_id, ACCOUNT);
        assert_eq!((source.folder_path.as_str(), source.uid), ("INBOX", 9));
        assert_eq!(source.stable_id, parsed.stable_id);
        let found: Vec<u32> = source.attachments.iter().map(|a| a.part_index).collect();
        let expected: Vec<u32> = parsed.attachments.iter().map(|a| a.part_index).collect();
        assert!(!found.is_empty());
        assert_eq!(found, expected);
        assert_eq!(store.message_source(id + 1).unwrap(), None);
    }

    #[test]
    fn reply_context_extends_the_reference_chain() {
        let (mut store, inbox) = store_with_inbox();
        let date = "Mon, 1 Jun 2026 10:00:00 +0000";
        let parsed = raw_message("c@x", "Re: Plan", date, &["a@x", "b@x"]);
        let id = store
            .upsert_message(ACCOUNT, inbox, &remote(1), &parsed, true)
            .unwrap();
        let context = store.reply_context(id).unwrap().unwrap();
        assert_eq!(context.account_id, ACCOUNT);
        assert_eq!(context.message_id.as_deref(), Some("c@x"));
        assert_eq!(context.references, ["a@x", "b@x", "c@x"]);
        assert!(context.reply_to.is_empty());
        assert_eq!(store.reply_context(id + 100).unwrap(), None);
    }

    fn raw_message(id: &str, subject: &str, date: &str, references: &[&str]) -> ParsedMessage {
        let mut raw = format!(
            "Message-ID: <{id}>\r\nSubject: {subject}\r\nDate: {date}\r\nFrom: a@x.test\r\n"
        );
        if let Some(last) = references.last() {
            let all: Vec<String> = references.iter().map(|r| format!("<{r}>")).collect();
            raw += &format!("In-Reply-To: <{last}>\r\nReferences: {}\r\n", all.join(" "));
        }
        raw += &format!("\r\ncuerpo de {id}\r\n");
        mime::parse(ACCOUNT, raw.as_bytes()).unwrap()
    }

    #[test]
    fn base_subject_strips_reply_and_forward_prefixes() {
        assert_eq!(base_subject("Re: RV:  Fwd: Hola: qué tal"), "Hola: qué tal");
        assert_eq!(base_subject("RE[2]: AW: Informe"), "Informe");
        assert_eq!(
            base_subject("Reunión: orden del día"),
            "Reunión: orden del día"
        );
        assert_eq!(base_subject("  "), "");
    }

    #[test]
    fn replies_join_the_thread_of_the_message_they_cite() {
        let (mut store, inbox) = store_with_inbox();
        for (uid, name) in [
            (1, "04-hilo-1.eml"),
            (2, "05-hilo-2.eml"),
            (3, "06-hilo-3.eml"),
        ] {
            store
                .upsert_message(ACCOUNT, inbox, &remote(uid), &fixture(name), true)
                .unwrap();
        }
        store
            .upsert_message(
                ACCOUNT,
                inbox,
                &remote(4),
                &fixture("01-texto-plano.eml"),
                true,
            )
            .unwrap();

        let threads = store.threads(ACCOUNT, Some(inbox), 10, 0).unwrap();
        assert_eq!(threads.len(), 2);
        let launch = &threads[0]; // el más reciente
        assert_eq!(launch.subject, "Fecha de lanzamiento");
        assert_eq!((launch.message_count, launch.unread_count), (3, 3));
        assert_eq!(launch.snippet, "Yo prefiero el 22, el 20 estoy fuera.");
        assert!(launch.first_date < launch.last_date);
        let uids: Vec<u32> = store
            .thread_messages(launch.id)
            .unwrap()
            .iter()
            .map(|m| m.uid)
            .collect();
        assert_eq!(uids, [1, 2, 3]);
    }

    #[test]
    fn same_subject_without_references_stays_separate() {
        let (mut store, inbox) = store_with_inbox();
        let date = "Mon, 02 Nov 2026 10:00:00 +0000";
        store
            .upsert_message(
                ACCOUNT,
                inbox,
                &remote(1),
                &raw_message("a@x", "Factura", date, &[]),
                true,
            )
            .unwrap();
        store
            .upsert_message(
                ACCOUNT,
                inbox,
                &remote(2),
                &raw_message("b@x", "Factura", date, &[]),
                true,
            )
            .unwrap();
        assert_eq!(store.threads(ACCOUNT, None, 10, 0).unwrap().len(), 2);
    }

    #[test]
    fn replies_are_grouped_even_before_their_parent_arrives() {
        let (mut store, inbox) = store_with_inbox();
        let date = |hour: u32| format!("Mon, 02 Nov 2026 {hour:02}:00:00 +0000");
        let mut add = |uid: u32, id: &str, subject: &str, hour: u32, refs: &[&str]| {
            let parsed = raw_message(id, subject, &date(hour), refs);
            store
                .upsert_message(ACCOUNT, inbox, &remote(uid), &parsed, true)
                .unwrap();
        };
        // Un mensaje suelto con el mismo asunto, que no debe acabar en el hilo.
        add(9, "otro@x", "Plan", 9, &[]);
        // Dos respuestas que solo citan a la raíz, y la raíz llega al final.
        add(1, "r1@x", "Re: Plan", 11, &["raiz@x"]);
        add(2, "r2@x", "Re: Plan", 12, &["raiz@x"]);

        // Ninguna cita a la otra, pero las une el mensaje que ambas citan.
        let threads = store.threads(ACCOUNT, None, 10, 0).unwrap();
        assert_eq!(threads.len(), 2);
        assert_eq!(
            (threads[0].subject.as_str(), threads[0].message_count),
            ("Plan", 2)
        );

        let parsed = raw_message("raiz@x", "Plan", &date(10), &[]);
        store
            .upsert_message(ACCOUNT, inbox, &remote(3), &parsed, true)
            .unwrap();
        let threads = store.threads(ACCOUNT, None, 10, 0).unwrap();
        assert_eq!(threads.len(), 2);
        assert_eq!(
            (threads[0].subject.as_str(), threads[0].message_count),
            ("Plan", 3)
        );
        assert_eq!(threads[1].message_count, 1);
    }

    #[test]
    fn a_draft_reply_does_not_move_its_thread_up() {
        let (mut store, inbox) = store_with_inbox();
        let original = raw_message("a@x.test", "Plan", "Mon, 1 Jun 2026 10:00:00 +0000", &[]);
        let reply = raw_message(
            "b@x.test",
            "Re: Plan",
            "Tue, 2 Jun 2026 10:00:00 +0000",
            &["a@x.test"],
        );
        store
            .upsert_message(ACCOUNT, inbox, &remote(1), &original, true)
            .unwrap();
        let mut draft = remote(2);
        draft.flags.draft = true;
        store
            .upsert_message(ACCOUNT, inbox, &draft, &reply, true)
            .unwrap();
        let thread = store.threads(ACCOUNT, None, 10, 0).unwrap().remove(0);
        assert_eq!(thread.last_date, original.date);
        assert_eq!(thread.snippet, "cuerpo de a@x.test");
        assert_eq!(thread.message_count, 2);

        // Un borrador suelto sí tiene fecha y extracto.
        store.delete_messages(inbox, &[1]).unwrap();
        let thread = store.threads(ACCOUNT, None, 10, 0).unwrap().remove(0);
        assert_eq!(thread.last_date, reply.date);
        assert_eq!(thread.snippet, "cuerpo de b@x.test");
    }

    #[test]
    fn copies_in_two_folders_count_once() {
        let (mut store, inbox) = store_with_inbox();
        let archive = store
            .upsert_folder(ACCOUNT, "Archive", Some("/"), None, true)
            .unwrap();
        let parsed = fixture("01-texto-plano.eml");
        store
            .upsert_message(ACCOUNT, inbox, &remote(1), &parsed, true)
            .unwrap();
        store
            .upsert_message(ACCOUNT, archive, &remote(9), &parsed, true)
            .unwrap();

        let threads = store.threads(ACCOUNT, None, 10, 0).unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].message_count, 1);
        assert_eq!(store.thread_messages(threads[0].id).unwrap().len(), 2);
        assert_eq!(
            store.threads(ACCOUNT, Some(archive), 10, 0).unwrap().len(),
            1
        );

        // Al borrar la carpeta, el hilo sigue vivo por la copia del INBOX.
        store.delete_folder(archive).unwrap();
        assert_eq!(
            store.threads(ACCOUNT, None, 10, 0).unwrap()[0].message_count,
            1
        );
        assert!(
            store
                .threads(ACCOUNT, Some(archive), 10, 0)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn thread_counters_follow_flags_and_deletions() {
        let (mut store, inbox) = store_with_inbox();
        for (uid, name) in [
            (1, "04-hilo-1.eml"),
            (2, "05-hilo-2.eml"),
            (3, "06-hilo-3.eml"),
        ] {
            store
                .upsert_message(ACCOUNT, inbox, &remote(uid), &fixture(name), true)
                .unwrap();
        }
        let seen_and_flagged = MessageFlags {
            seen: true,
            flagged: true,
            ..MessageFlags::default()
        };
        store.set_flags(inbox, 1, seen_and_flagged, None).unwrap();
        let thread = store.threads(ACCOUNT, None, 10, 0).unwrap().remove(0);
        assert_eq!((thread.unread_count, thread.flagged_count), (2, 1));

        // Al borrar el último mensaje, el extracto pasa a ser el del anterior.
        store.delete_messages(inbox, &[3]).unwrap();
        let thread = store.threads(ACCOUNT, None, 10, 0).unwrap().remove(0);
        assert_eq!(thread.message_count, 2);
        assert_eq!(thread.snippet, "Por mi bien.");

        store.delete_messages(inbox, &[1, 2]).unwrap();
        assert!(store.threads(ACCOUNT, None, 10, 0).unwrap().is_empty());
    }

    #[test]
    fn uid_validity_reset_removes_emptied_threads() {
        let (mut store, inbox) = store_with_inbox();
        store.set_folder_sync_state(inbox, 1, None, None).unwrap();
        store
            .upsert_message(
                ACCOUNT,
                inbox,
                &remote(1),
                &fixture("01-texto-plano.eml"),
                true,
            )
            .unwrap();
        store.set_folder_sync_state(inbox, 2, None, None).unwrap();
        assert!(store.threads(ACCOUNT, None, 10, 0).unwrap().is_empty());
    }

    #[test]
    fn account_settings_are_saved_and_listed() {
        let (store, _) = store_with_inbox();
        assert!(!store.set_account_settings("otra", "gmail", "{}").unwrap());
        assert!(
            store
                .set_account_settings(ACCOUNT, "gmail", r#"{"limite":500}"#)
                .unwrap()
        );
        // Actualizar nombre o dirección no borra los ajustes.
        store
            .upsert_account(ACCOUNT, "ana@cuelebre.test", "Ana P.")
            .unwrap();
        let account = store.account(ACCOUNT).unwrap().unwrap();
        assert_eq!(
            (
                account.provider.as_str(),
                account.settings.as_str(),
                account.display_name.as_str()
            ),
            ("gmail", r#"{"limite":500}"#, "Ana P.")
        );
        assert_eq!(store.accounts().unwrap(), vec![account]);
        assert!(store.account("otra").unwrap().is_none());
    }

    #[test]
    fn a_binned_message_leaves_the_thread_unless_the_bin_is_what_is_open() {
        let (mut store, inbox) = store_with_inbox();
        let bin = store
            .upsert_folder(ACCOUNT, "Trash", Some("/"), Some(FolderRole::Trash), true)
            .unwrap();
        let first = fixture("04-hilo-1.eml");
        let second = fixture("05-hilo-2.eml");
        store
            .upsert_message(ACCOUNT, inbox, &remote(1), &first, true)
            .unwrap();
        store
            .upsert_message(ACCOUNT, bin, &remote(1), &second, true)
            .unwrap();
        let thread = store.threads(ACCOUNT, None, 10, 0).unwrap().remove(0);
        let folders = |prefer| -> Vec<i64> {
            store
                .thread_details(thread.id, prefer)
                .unwrap()
                .iter()
                .map(|detail| detail.summary.folder_id)
                .collect()
        };
        assert_eq!(folders(None), [inbox]);
        assert_eq!(folders(Some(inbox)), [inbox]);
        // En la papelera se ve la conversación entera, para saber de qué era.
        assert_eq!(folders(Some(bin)), [inbox, bin]);

        // Un hilo que solo está en la papelera se puede leer desde una búsqueda.
        let (mut store, _) = store_with_inbox();
        let bin = store
            .upsert_folder(ACCOUNT, "Trash", Some("/"), Some(FolderRole::Trash), true)
            .unwrap();
        store
            .upsert_message(ACCOUNT, bin, &remote(1), &first, true)
            .unwrap();
        let thread = store.threads(ACCOUNT, None, 10, 0).unwrap().remove(0);
        assert_eq!(store.thread_details(thread.id, None).unwrap().len(), 1);
    }

    #[test]
    fn a_thread_is_read_once_per_message_with_recipients_and_body() {
        let (mut store, inbox) = store_with_inbox();
        let archive = store
            .upsert_folder(
                ACCOUNT,
                "Archive",
                Some("/"),
                Some(FolderRole::Archive),
                true,
            )
            .unwrap();
        let first = fixture("04-hilo-1.eml");
        let second = fixture("05-hilo-2.eml");
        store
            .upsert_message(ACCOUNT, inbox, &remote(1), &first, true)
            .unwrap();
        store
            .upsert_message(ACCOUNT, inbox, &remote(2), &second, true)
            .unwrap();
        // El primer mensaje también está archivado: es el mismo, no otro.
        store
            .upsert_message(ACCOUNT, archive, &remote(7), &first, true)
            .unwrap();

        let thread = store.threads(ACCOUNT, None, 10, 0).unwrap().remove(0);
        let details = store.thread_details(thread.id, None).unwrap();
        assert_eq!(details.len(), 2);
        assert!(!details[0].to.is_empty());
        assert!(
            details[0]
                .text
                .as_deref()
                .is_some_and(|text| !text.is_empty())
        );
        assert_eq!(details[0].summary.folder_id, inbox);

        let details = store.thread_details(thread.id, Some(archive)).unwrap();
        assert_eq!(
            (details[0].summary.folder_id, details[0].summary.uid),
            (archive, 7)
        );
        assert_eq!(details[1].summary.folder_id, inbox);

        let participants = store.thread_participants(thread.id).unwrap();
        assert_eq!(participants.len(), 2);
        assert_eq!(store.folder_counts(inbox).unwrap(), (2, 2));
        assert_eq!(store.folder_counts(archive).unwrap(), (1, 1));
    }

    /// Una bandeja con un poco de todo para probar los filtros.
    fn store_to_search() -> Store {
        let (mut store, inbox) = store_with_inbox();
        let trash = store
            .upsert_folder(
                ACCOUNT,
                "Papelera",
                Some("/"),
                Some(FolderRole::Trash),
                true,
            )
            .unwrap();
        let project = store
            .upsert_folder(ACCOUNT, "Proyectos/Lanzamiento", Some("/"), None, true)
            .unwrap();
        let mut add = |folder: i64, uid: u32, from: &str, subject: &str, date: &str, body: &str| {
            let raw = format!(
                "From: {from}\r\nTo: Ana <ana@cuelebre.test>\r\nSubject: {subject}\r\n\
                 Date: {date}\r\nMessage-ID: <b{folder}-{uid}@x>\r\nContent-Type: text/plain; \
                 charset=utf-8\r\n\r\n{body}\r\n"
            );
            let state = RemoteState {
                uid,
                flags: MessageFlags {
                    seen: uid.is_multiple_of(2),
                    flagged: uid == 3,
                    ..MessageFlags::default()
                },
                ..RemoteState::default()
            };
            let parsed = mime::parse(ACCOUNT, raw.as_bytes()).unwrap();
            store
                .upsert_message(ACCOUNT, folder, &state, &parsed, true)
                .unwrap();
        };
        let bea = "Bea Campos <bea@cuelebre.test>";
        let gorka = "Gorka Etxea <gorka@estudio.example>";
        add(
            inbox,
            1,
            bea,
            "Reunión del lunes",
            "Mon, 02 Mar 2026 10:00:00 +0000",
            "Nos vemos en la sala grande.",
        );
        add(
            inbox,
            2,
            gorka,
            "Factura de marzo",
            "Tue, 10 Mar 2026 10:00:00 +0000",
            "Adjunto la factura. El importe incluye la reunión de arranque.",
        );
        add(
            inbox,
            3,
            gorka,
            "Presupuesto",
            "Thu, 15 Jan 2026 10:00:00 +0000",
            "Te paso las facturas pendientes y el presupuesto.",
        );
        add(
            trash,
            4,
            bea,
            "Factura vieja",
            "Sat, 10 Jan 2026 10:00:00 +0000",
            "Esta ya no vale.",
        );
        add(
            project,
            5,
            bea,
            "Lanzamiento: fechas",
            "Fri, 20 Mar 2026 10:00:00 +0000",
            "Propongo el 14 de abril.",
        );
        store
    }

    #[test]
    fn filters_narrow_what_is_found() {
        let store = store_to_search();
        let subjects = |query: &str| -> Vec<String> {
            store
                .search_threads(ACCOUNT, query, 20)
                .unwrap()
                .into_iter()
                .map(|found| found.thread.subject)
                .collect()
        };
        // Del más reciente al más antiguo, sin tildes ni plurales, y sin la papelera.
        assert_eq!(subjects("factura"), ["Factura de marzo", "Presupuesto"]);
        assert_eq!(subjects("FACTURAS"), subjects("factura"));
        assert_eq!(
            subjects("reunion"),
            ["Factura de marzo", "Reunión del lunes"]
        );
        assert_eq!(subjects("reuniones"), subjects("reunión"));
        assert_eq!(subjects("in:trash factura"), ["Factura vieja"]);
        assert_eq!(subjects("in:all factura").len(), 3);
        assert_eq!(subjects("de:gorka -asunto:factura"), ["Presupuesto"]);
        assert_eq!(
            subjects("from:bea OR is:starred"),
            ["Lanzamiento: fechas", "Reunión del lunes", "Presupuesto"]
        );
        assert_eq!(
            subjects("is:unread"),
            ["Lanzamiento: fechas", "Reunión del lunes", "Presupuesto"]
        );
        assert_eq!(subjects("is:read"), ["Factura de marzo"]);
        assert_eq!(subjects("en:lanzamiento"), ["Lanzamiento: fechas"]);
        assert_eq!(
            subjects("in:Proyectos/Lanzamiento"),
            subjects("en:lanzamiento")
        );
        assert_eq!(subjects("in:lanza"), Vec::<String>::new());
        assert_eq!(subjects("in:%"), Vec::<String>::new());
        assert_eq!(
            subjects("desde:2026-03-01 antes:2026-03-15"),
            ["Factura de marzo", "Reunión del lunes"]
        );
        assert_eq!(subjects("before:2026-02"), ["Presupuesto"]);
        assert_eq!(
            subjects("(reunión OR presupuesto) de:gorka"),
            ["Factura de marzo", "Presupuesto"]
        );
        assert_eq!(subjects("\"sala grande\""), ["Reunión del lunes"]);
        assert_eq!(subjects("\"grande sala\""), Vec::<String>::new());
        assert_eq!(subjects("to:ana has:attachment"), Vec::<String>::new());
        // Nada de lo que se escriba llega al índice como operador.
        for odd in [
            "\"",
            "a\"b",
            "NEAR(a b)",
            "subject:\"",
            "*",
            "a* OR",
            "col:x",
            "^a",
            "{a}",
            "a AND",
        ] {
            store.search_threads(ACCOUNT, odd, 20).unwrap();
        }
        assert!(matches!(
            store.search_threads(ACCOUNT, "before:nunca", 20),
            Err(StoreError::Query(_))
        ));
    }

    #[test]
    fn what_was_found_is_marked() {
        let store = store_to_search();
        let found = store
            .search_threads(ACCOUNT, "facturas importe", 20)
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].subject.as_deref(),
            Some("\u{2}Factura\u{3} de marzo")
        );
        assert_eq!(
            found[0].excerpt.as_deref(),
            Some(
                "Adjunto la \u{2}factura\u{3}. El \u{2}importe\u{3} incluye la reunión de arranque."
            )
        );
        // Lo que se excluye no se marca, y sin texto no hay nada que marcar.
        let found = store
            .search_threads(ACCOUNT, "presupuesto -xyz", 20)
            .unwrap();
        assert!(!found[0].excerpt.as_deref().unwrap().contains("xyz"));
        let found = store.search_threads(ACCOUNT, "is:starred", 20).unwrap();
        assert_eq!(
            (found[0].subject.clone(), found[0].excerpt.clone()),
            (None, None)
        );
    }

    /// Se ejecuta a mano: `cargo test -p cuelebre-core --release -- --ignored big`.
    #[test]
    #[ignore = "tarda; mide la búsqueda en un buzón grande"]
    fn big_mailboxes_are_searched_quickly() {
        const WORDS: [&str; 16] = [
            "factura",
            "reunión",
            "presupuesto",
            "viaje",
            "informe",
            "contrato",
            "pedido",
            "entrega",
            "proyecto",
            "revisión",
            "calendario",
            "oferta",
            "pago",
            "billete",
            "reserva",
            "nota",
        ];
        let (mut store, inbox) = store_with_inbox();
        let total = 100_000u32;
        for uid in 1..=total {
            let pick = |n: u32| WORDS[((uid.wrapping_mul(2_654_435_761) >> n) % 16) as usize];
            // Relleno variado y, en uno de cada diez mensajes, cada palabra buscada.
            let mix = |n: u32| uid.wrapping_add(n).wrapping_mul(2_246_822_519) >> 7;
            let mut body: Vec<String> = (0..60).map(|n| format!("w{}", mix(n) % 5000)).collect();
            for (n, word) in WORDS.iter().enumerate() {
                if mix(100 + n as u32).is_multiple_of(10) {
                    body.push((*word).to_owned());
                }
            }
            let raw = format!(
                "From: Persona {a} <p{a}@cuelebre.test>\r\nTo: ana@cuelebre.test\r\n\
                 Subject: {} {} {uid}\r\nDate: Mon, 02 Mar 2026 10:00:00 +0000\r\n\
                 Message-ID: <g{uid}@x>\r\n\r\n{}\r\n",
                pick(3),
                pick(9),
                body.join(" "),
                a = uid % 300,
            );
            let state = RemoteState {
                uid,
                internal_date: Some(1_700_000_000 + i64::from(uid) * 60),
                flags: MessageFlags {
                    seen: !uid.is_multiple_of(10),
                    ..MessageFlags::default()
                },
                ..RemoteState::default()
            };
            let parsed = mime::parse(ACCOUNT, raw.as_bytes()).unwrap();
            store
                .upsert_message(ACCOUNT, inbox, &state, &parsed, true)
                .unwrap();
        }
        for query in [
            "factura",
            "fact",
            "factura reunión viaje",
            "de:p17 presupuesto",
            "is:unread",
            "asunto:contrato is:unread antes:2026-04",
            "(oferta OR pago) -billete de:p4",
            "\"no está\"",
            "99999",
        ] {
            let start = std::time::Instant::now();
            let found = store.search_threads(ACCOUNT, query, 50).unwrap();
            let took = start.elapsed();
            println!(
                "{:>4} ms  {:>2} hilos  {query}",
                took.as_millis(),
                found.len()
            );
            assert!(took.as_millis() < 100, "{query}: {took:?}");
        }
    }

    #[test]
    fn searching_returns_each_matching_thread_once() {
        let (mut store, inbox) = store_with_inbox();
        for (uid, name) in [
            (1, "04-hilo-1.eml"),
            (2, "05-hilo-2.eml"),
            (3, "01-texto-plano.eml"),
        ] {
            store
                .upsert_message(ACCOUNT, inbox, &remote(uid), &fixture(name), true)
                .unwrap();
        }
        let subject = store.threads(ACCOUNT, None, 10, 0).unwrap();
        let thread = subject
            .iter()
            .find(|thread| thread.message_count == 2)
            .unwrap();
        let word = thread.subject.split_whitespace().last().unwrap();
        let found = store.search_threads(ACCOUNT, word, 10).unwrap();
        assert_eq!(
            found
                .iter()
                .filter(|hit| hit.thread.id == thread.id)
                .count(),
            1
        );
        assert!(store.search_threads(ACCOUNT, "", 10).unwrap().is_empty());
        assert!(store.search_threads("otra", word, 10).unwrap().is_empty());
    }
}
