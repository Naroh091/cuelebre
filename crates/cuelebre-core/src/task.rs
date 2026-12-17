// SPDX-License-Identifier: GPL-3.0-only

//! Cola de tareas: lo que el usuario ha hecho y aún falta aplicar en el servidor.
//!
//! Una tarea tiene dos fases, como en Mailspring. La fase local ocurre al
//! encolarla, en la misma transacción que la guarda, para que la interfaz
//! responda al instante. La fase remota la ejecuta el motor de sincronización
//! cuando hay conexión. Si el servidor la rechaza, el efecto local se deshace.
//!
//! Una tarea puede guardarse con una espera. Mientras no empiece a enviarse,
//! el usuario puede deshacerla y el servidor no llega a saber nada de ella.
//!
//! Las tareas se guardan en disco: sobreviven a un cierre y se reintentan.
//! Repetir la fase remota de cualquiera de ellas es inofensivo.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::model::{FolderRole, MessageFlags};
use crate::snapshot;
use crate::store::{Store, StoreError, delete_messages_in, set_flags_in};

type Result<T> = std::result::Result<T, StoreError>;

/// Una marca que el usuario puede poner o quitar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// Leído.
    Seen,
    /// Destacado.
    Flagged,
}

impl Mark {
    /// Nombre de la marca en IMAP.
    pub fn imap_name(self) -> &'static str {
        match self {
            Self::Seen => "\\Seen",
            Self::Flagged => "\\Flagged",
        }
    }

    fn get(self, flags: MessageFlags) -> bool {
        match self {
            Self::Seen => flags.seen,
            Self::Flagged => flags.flagged,
        }
    }

    fn set(self, flags: &mut MessageFlags, value: bool) {
        match self {
            Self::Seen => flags.seen = value,
            Self::Flagged => flags.flagged = value,
        }
    }
}

/// Qué hay que hacer en el servidor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskKind {
    /// Poner o quitar una marca.
    SetMark {
        folder_id: i64,
        uids: Vec<u32>,
        mark: Mark,
        value: bool,
    },
    /// Mover mensajes a otra carpeta.
    Move {
        folder_id: i64,
        uids: Vec<u32>,
        destination_id: i64,
    },
    /// Borrar mensajes del todo.
    Delete { folder_id: i64, uids: Vec<u32> },
}

impl TaskKind {
    /// Carpeta de la que salen los mensajes.
    pub fn folder_id(&self) -> i64 {
        match self {
            Self::SetMark { folder_id, .. }
            | Self::Move { folder_id, .. }
            | Self::Delete { folder_id, .. } => *folder_id,
        }
    }

    /// Mensajes afectados.
    pub fn uids(&self) -> &[u32] {
        match self {
            Self::SetMark { uids, .. } | Self::Move { uids, .. } | Self::Delete { uids, .. } => {
                uids
            }
        }
    }
}

/// En qué punto está una tarea.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    /// Falta aplicarla en el servidor.
    Pending,
    /// Aplicada.
    Done,
    /// El servidor la rechazó o se agotaron los intentos; su efecto local se deshizo.
    Failed,
}

impl TaskState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "done" => Self::Done,
            "failed" => Self::Failed,
            _ => Self::Pending,
        }
    }
}

/// Una tarea guardada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: i64,
    pub account_id: String,
    pub kind: TaskKind,
    pub state: TaskState,
    /// Veces que se ha intentado la fase remota sin éxito.
    pub attempts: u32,
    pub last_error: Option<String>,
    /// Segundos Unix.
    pub created_at: i64,
    /// No se reintenta antes de este momento (segundos Unix).
    pub next_attempt_at: i64,
}

/// Mensajes de una carpeta que la sincronización no debe tocar todavía, porque
/// hay tareas pendientes que el servidor aún no conoce.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Protected {
    /// Sus marcas locales mandan sobre las del servidor.
    pub marks: HashSet<u32>,
    /// Ya no están aquí para el usuario: no hay que volver a descargarlos.
    pub removed: HashSet<u32>,
}

const TASK_COLUMNS: &str =
    "id, account_id, kind, state, attempts, last_error, created_at, next_attempt_at";

fn task_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(Task, String)> {
    let kind: String = row.get(2)?;
    let state: String = row.get(3)?;
    Ok((
        Task {
            id: row.get(0)?,
            account_id: row.get(1)?,
            // Se sustituye después de leer el JSON.
            kind: TaskKind::Delete {
                folder_id: 0,
                uids: Vec::new(),
            },
            state: TaskState::parse(&state),
            attempts: row.get(4)?,
            last_error: row.get(5)?,
            created_at: row.get(6)?,
            next_attempt_at: row.get(7)?,
        },
        kind,
    ))
}

fn with_kind((mut task, kind): (Task, String)) -> Result<Task> {
    task.kind = serde_json::from_str(&kind)?;
    Ok(task)
}

fn query_tasks(conn: &Connection, sql: &str, args: impl rusqlite::Params) -> Result<Vec<Task>> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(args, task_from_row)?;
    let mut tasks = Vec::new();
    for row in rows {
        tasks.push(with_kind(row?)?);
    }
    Ok(tasks)
}

/// Aplica el efecto local de una tarea. Devuelve en JSON lo que hace falta para
/// deshacerla: los UID cuya marca cambió o una copia de los mensajes quitados.
fn apply_locally(conn: &Connection, kind: &TaskKind) -> Result<String> {
    match kind {
        TaskKind::SetMark {
            folder_id,
            uids,
            mark,
            value,
        } => {
            let mut changed = Vec::new();
            for &uid in uids {
                let Some(mut flags) = flags_in(conn, *folder_id, uid)? else {
                    continue;
                };
                if mark.get(flags) != *value {
                    mark.set(&mut flags, *value);
                    set_flags_in(conn, *folder_id, uid, flags, None)?;
                    changed.push(uid);
                }
            }
            Ok(serde_json::to_string(&changed)?)
        }
        TaskKind::Move {
            folder_id, uids, ..
        }
        | TaskKind::Delete { folder_id, uids } => {
            let removed = snapshot::take(conn, *folder_id, uids)?;
            delete_messages_in(conn, *folder_id, uids)?;
            Ok(serde_json::to_string(&removed)?)
        }
    }
}

/// Deshace el efecto local de una tarea. Devuelve los hilos a los que han
/// vuelto sus mensajes, si los había quitado.
fn revert_locally(conn: &Connection, kind: &TaskKind, undo: &str) -> Result<Vec<i64>> {
    match kind {
        TaskKind::SetMark {
            folder_id,
            mark,
            value,
            ..
        } => {
            let changed: Vec<u32> = serde_json::from_str(undo)?;
            for uid in changed {
                if let Some(mut flags) = flags_in(conn, *folder_id, uid)? {
                    mark.set(&mut flags, !value);
                    set_flags_in(conn, *folder_id, uid, flags, None)?;
                }
            }
            Ok(Vec::new())
        }
        TaskKind::Move { folder_id, .. } | TaskKind::Delete { folder_id, .. } => {
            let removed: Vec<snapshot::Snapshot> = serde_json::from_str(undo)?;
            let threads = snapshot::restore(conn, &removed)?;
            // La copia puede haberse quedado atrás: sin este dato, la próxima
            // sincronización compara la carpeta entera con el servidor.
            conn.execute(
                "UPDATE folder SET highest_modseq = NULL WHERE id = ?1",
                [folder_id],
            )?;
            Ok(threads)
        }
    }
}

fn flags_in(conn: &Connection, folder_id: i64, uid: u32) -> Result<Option<MessageFlags>> {
    Ok(conn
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

impl Store {
    /// Guarda una tarea y aplica su efecto local, todo o nada.
    pub fn enqueue_task(&mut self, account_id: &str, kind: &TaskKind) -> Result<Task> {
        self.enqueue_held_task(account_id, kind, 0)
    }

    /// Como [`Self::enqueue_task`], pero no se envía al servidor hasta pasados
    /// `hold` segundos. Mientras tanto se puede deshacer con [`Self::undo_tasks`].
    pub fn enqueue_held_task(
        &mut self,
        account_id: &str,
        kind: &TaskKind,
        hold: u32,
    ) -> Result<Task> {
        let tx = self.conn.transaction()?;
        let undo = apply_locally(&tx, kind)?;
        tx.execute(
            "INSERT INTO task (account_id, folder_id, kind, undo, next_attempt_at)
             VALUES (?1, ?2, ?3, ?4, CASE ?5 WHEN 0 THEN 0 ELSE unixepoch() + ?5 END)",
            params![
                account_id,
                kind.folder_id(),
                serde_json::to_string(kind)?,
                undo,
                hold
            ],
        )?;
        let id = tx.last_insert_rowid();
        let task = tx.query_row(
            &format!("SELECT {TASK_COLUMNS} FROM task WHERE id = ?1"),
            [id],
            task_from_row,
        )?;
        tx.commit()?;
        with_kind(task)
    }

    /// Deshace tareas que aún no han empezado a enviarse, todas o ninguna.
    ///
    /// Devuelve los hilos a los que han vuelto los mensajes, o `None` si alguna
    /// ya ha salido hacia el servidor (o no existe) y no se ha deshecho nada.
    pub fn undo_tasks(&mut self, account_id: &str, ids: &[i64]) -> Result<Option<Vec<i64>>> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut threads = Vec::new();
        // De la última a la primera, por si una partía del resultado de otra.
        for id in ids.iter().rev() {
            let row: Option<(String, String)> = tx
                .query_row(
                    "DELETE FROM task
                     WHERE id = ?1 AND account_id = ?2 AND state = 'pending' AND started = 0
                     RETURNING kind, undo",
                    params![id, account_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            // Al salir sin confirmar, la transacción se descarta entera.
            let Some((kind, undo)) = row else {
                return Ok(None);
            };
            threads.extend(revert_locally(&tx, &serde_json::from_str(&kind)?, &undo)?);
        }
        tx.commit()?;
        threads.sort_unstable();
        threads.dedup();
        Ok(Some(threads))
    }

    /// Anota que una tarea va a enviarse al servidor: desde aquí ya no se puede
    /// deshacer. Devuelve `false` si el usuario la ha deshecho antes.
    pub fn start_task(&self, id: i64) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE task SET started = 1 WHERE id = ?1 AND state = 'pending'",
            [id],
        )? > 0)
    }

    /// Envía mensajes a la papelera, o los borra del todo según
    /// [`Self::trash_kind`].
    pub fn enqueue_trash(
        &mut self,
        account_id: &str,
        folder_id: i64,
        uids: &[u32],
    ) -> Result<Task> {
        let kind = self.trash_kind(account_id, folder_id, uids)?;
        self.enqueue_task(account_id, &kind)
    }

    /// Qué significa eliminar unos mensajes: moverlos a la papelera o, si ya
    /// están en ella o la cuenta no tiene, borrarlos del todo.
    pub fn trash_kind(&self, account_id: &str, folder_id: i64, uids: &[u32]) -> Result<TaskKind> {
        let trash = self
            .folders(account_id)?
            .into_iter()
            .find(|folder| folder.role == Some(FolderRole::Trash));
        let uids = uids.to_vec();
        Ok(match trash {
            Some(trash) if trash.id != folder_id => TaskKind::Move {
                folder_id,
                uids,
                destination_id: trash.id,
            },
            _ => TaskKind::Delete { folder_id, uids },
        })
    }

    /// Una tarea por su identificador.
    pub fn task(&self, id: i64) -> Result<Option<Task>> {
        self.conn
            .query_row(
                &format!("SELECT {TASK_COLUMNS} FROM task WHERE id = ?1"),
                [id],
                task_from_row,
            )
            .optional()?
            .map(with_kind)
            .transpose()
    }

    /// Tareas pendientes de una cuenta que ya toca intentar, en el orden en que se crearon.
    pub fn due_tasks(&self, account_id: &str, now: i64) -> Result<Vec<Task>> {
        query_tasks(
            &self.conn,
            &format!(
                "SELECT {TASK_COLUMNS} FROM task
                 WHERE account_id = ?1 AND state = 'pending' AND next_attempt_at <= ?2
                 ORDER BY id"
            ),
            params![account_id, now],
        )
    }

    /// Las últimas tareas de una cuenta, de la más reciente a la más antigua.
    pub fn tasks(&self, account_id: &str, limit: u32) -> Result<Vec<Task>> {
        query_tasks(
            &self.conn,
            &format!(
                "SELECT {TASK_COLUMNS} FROM task WHERE account_id = ?1 ORDER BY id DESC LIMIT ?2"
            ),
            params![account_id, limit],
        )
    }

    /// Marca una tarea como aplicada en el servidor.
    pub fn complete_task(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE task SET state = ?2, updated_at = unixepoch(), last_error = NULL, undo = '[]'
             WHERE id = ?1",
            params![id, TaskState::Done.as_str()],
        )?;
        Ok(())
    }

    /// Anota un intento fallido que merece otro, no antes de `next_attempt_at`.
    pub fn retry_task(&self, id: i64, error: &str, next_attempt_at: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE task SET attempts = attempts + 1, last_error = ?2, next_attempt_at = ?3,
                    updated_at = unixepoch()
             WHERE id = ?1 AND state = 'pending'",
            params![id, error, next_attempt_at],
        )?;
        Ok(())
    }

    /// Da una tarea por perdida y deshace su efecto local.
    ///
    /// Las marcas vuelven a su valor anterior y los mensajes movidos o borrados,
    /// a su carpeta.
    pub fn fail_task(&mut self, id: i64, error: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        let row: Option<(String, String)> = tx
            .query_row(
                "UPDATE task SET state = 'failed', attempts = attempts + 1, last_error = ?2,
                        updated_at = unixepoch()
                 WHERE id = ?1 AND state = 'pending' RETURNING kind, undo",
                params![id, error],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((kind, undo)) = row {
            revert_locally(&tx, &serde_json::from_str(&kind)?, &undo)?;
            tx.execute("UPDATE task SET undo = '[]' WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Mensajes de una carpeta afectados por tareas aún pendientes.
    pub fn protected_uids(&self, folder_id: i64) -> Result<Protected> {
        let mut protected = Protected::default();
        let mut statement = self
            .conn
            .prepare("SELECT kind FROM task WHERE folder_id = ?1 AND state = 'pending'")?;
        let kinds = statement.query_map([folder_id], |row| row.get::<_, String>(0))?;
        for kind in kinds {
            match serde_json::from_str(&kind?)? {
                TaskKind::SetMark { uids, .. } => protected.marks.extend(uids),
                TaskKind::Move { uids, .. } | TaskKind::Delete { uids, .. } => {
                    protected.removed.extend(uids);
                }
            }
        }
        Ok(protected)
    }

    /// Borra las tareas terminadas (aplicadas o fallidas) anteriores a `before`.
    pub fn prune_tasks(&self, before: i64) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM task WHERE state != 'pending' AND updated_at < ?1",
            [before],
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime;
    use crate::store::RemoteState;

    const ACCOUNT: &str = "cuenta";

    /// Almacén con INBOX y papelera, y tres mensajes (UID 1 a 3) en el INBOX.
    fn store() -> (Store, i64, i64) {
        let mut store = Store::open_in_memory().unwrap();
        store
            .upsert_account(ACCOUNT, "ana@cuelebre.test", "Ana")
            .unwrap();
        let inbox = store
            .upsert_folder(ACCOUNT, "INBOX", Some("/"), Some(FolderRole::Inbox), true)
            .unwrap();
        let trash = store
            .upsert_folder(ACCOUNT, "Trash", Some("/"), Some(FolderRole::Trash), true)
            .unwrap();
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dev/mail/fixtures");
        for (uid, name) in [
            (1, "01-texto-plano.eml"),
            (2, "02-html-alternativa.eml"),
            (3, "03-adjunto.eml"),
        ] {
            let parsed =
                mime::parse(ACCOUNT, &std::fs::read(fixtures.join(name)).unwrap()).unwrap();
            let state = RemoteState {
                uid,
                size: 100,
                ..RemoteState::default()
            };
            store
                .upsert_message(ACCOUNT, inbox, &state, &parsed, true)
                .unwrap();
        }
        (store, inbox, trash)
    }

    fn seen(store: &Store, folder: i64, uid: u32) -> bool {
        store.flags(folder, uid).unwrap().unwrap().seen
    }

    fn mark_seen(folder_id: i64, uids: &[u32]) -> TaskKind {
        TaskKind::SetMark {
            folder_id,
            uids: uids.to_vec(),
            mark: Mark::Seen,
            value: true,
        }
    }

    #[test]
    fn enqueueing_applies_the_local_effect_and_saves_the_task() {
        let (mut store, inbox, _) = store();
        let task = store
            .enqueue_task(ACCOUNT, &mark_seen(inbox, &[1, 2]))
            .unwrap();
        assert!(seen(&store, inbox, 1) && seen(&store, inbox, 2) && !seen(&store, inbox, 3));
        assert_eq!((task.state, task.attempts), (TaskState::Pending, 0));
        assert_eq!(store.due_tasks(ACCOUNT, 0).unwrap(), vec![task.clone()]);
        assert_eq!(store.task(task.id).unwrap(), Some(task));
    }

    #[test]
    fn completed_tasks_leave_the_queue_and_keep_their_effect() {
        let (mut store, inbox, _) = store();
        let task = store
            .enqueue_task(ACCOUNT, &mark_seen(inbox, &[1]))
            .unwrap();
        store.complete_task(task.id).unwrap();
        assert!(store.due_tasks(ACCOUNT, i64::MAX).unwrap().is_empty());
        assert_eq!(store.task(task.id).unwrap().unwrap().state, TaskState::Done);
        assert!(seen(&store, inbox, 1));
        assert!(store.protected_uids(inbox).unwrap().marks.is_empty());
    }

    #[test]
    fn a_failed_mark_is_undone_only_where_it_changed_something() {
        let (mut store, inbox, _) = store();
        // El mensaje 2 ya estaba leído antes de la tarea: debe seguir así.
        let first = store
            .enqueue_task(ACCOUNT, &mark_seen(inbox, &[2]))
            .unwrap();
        store.complete_task(first.id).unwrap();

        let task = store
            .enqueue_task(ACCOUNT, &mark_seen(inbox, &[1, 2]))
            .unwrap();
        store.fail_task(task.id, "el servidor dijo que no").unwrap();
        assert!(!seen(&store, inbox, 1));
        assert!(seen(&store, inbox, 2));
        let failed = store.task(task.id).unwrap().unwrap();
        assert_eq!((failed.state, failed.attempts), (TaskState::Failed, 1));
        assert_eq!(
            failed.last_error.as_deref(),
            Some("el servidor dijo que no")
        );
    }

    #[test]
    fn retries_wait_until_their_time() {
        let (mut store, inbox, _) = store();
        let task = store
            .enqueue_task(ACCOUNT, &mark_seen(inbox, &[1]))
            .unwrap();
        store.retry_task(task.id, "sin conexión", 500).unwrap();
        assert!(store.due_tasks(ACCOUNT, 499).unwrap().is_empty());
        let due = store.due_tasks(ACCOUNT, 500).unwrap();
        assert_eq!((due.len(), due[0].attempts), (1, 1));
        // El efecto local se mantiene mientras se reintenta.
        assert!(seen(&store, inbox, 1));
    }

    #[test]
    fn trash_moves_first_and_deletes_from_the_trash() {
        let (mut store, inbox, trash) = store();
        let task = store.enqueue_trash(ACCOUNT, inbox, &[1]).unwrap();
        assert_eq!(
            task.kind,
            TaskKind::Move {
                folder_id: inbox,
                uids: vec![1],
                destination_id: trash
            }
        );
        assert_eq!(store.message_count(inbox).unwrap(), 2);

        let task = store.enqueue_trash(ACCOUNT, trash, &[9]).unwrap();
        assert_eq!(
            task.kind,
            TaskKind::Delete {
                folder_id: trash,
                uids: vec![9]
            }
        );
    }

    #[test]
    fn pending_tasks_protect_their_messages_from_sync() {
        let (mut store, inbox, trash) = store();
        store
            .enqueue_task(ACCOUNT, &mark_seen(inbox, &[1]))
            .unwrap();
        let moved = store.enqueue_trash(ACCOUNT, inbox, &[2, 3]).unwrap();
        let protected = store.protected_uids(inbox).unwrap();
        assert_eq!(protected.marks, HashSet::from([1]));
        assert_eq!(protected.removed, HashSet::from([2, 3]));
        assert_eq!(store.protected_uids(trash).unwrap(), Protected::default());

        store.fail_task(moved.id, "no").unwrap();
        assert!(store.protected_uids(inbox).unwrap().removed.is_empty());
    }

    #[test]
    fn undoing_a_held_move_brings_everything_back() {
        let (mut store, inbox, _) = store();
        store
            .enqueue_task(ACCOUNT, &mark_seen(inbox, &[3]))
            .unwrap();
        let look = |store: &Store| {
            let thread = store
                .search_threads(ACCOUNT, "adjunto", 10)
                .unwrap()
                .first()
                .map(|found| found.thread.id);
            let messages = thread.map(|id| store.thread_details(id, None).unwrap());
            (messages, store.messages(inbox, 10, 0).unwrap())
        };
        let before = look(&store);
        assert!(before.0.is_some());

        let kind = store.trash_kind(ACCOUNT, inbox, &[3]).unwrap();
        let task = store.enqueue_held_task(ACCOUNT, &kind, 10).unwrap();
        assert_eq!(store.message_count(inbox).unwrap(), 2);
        assert!(look(&store).0.is_none());
        // Espera su momento sin que nadie la envíe.
        assert!(task.next_attempt_at >= task.created_at + 10);
        let due = store.due_tasks(ACCOUNT, task.created_at).unwrap();
        assert!(due.iter().all(|other| other.id != task.id));

        let threads = store.undo_tasks(ACCOUNT, &[task.id]).unwrap().unwrap();
        assert_eq!(threads.len(), 1);
        // Texto, adjuntos, marcas, búsqueda e hilo: como si no hubiera pasado.
        let after = look(&store);
        assert_eq!(format!("{before:?}"), format!("{after:?}"));
        assert!(store.task(task.id).unwrap().is_none());
        assert!(store.protected_uids(inbox).unwrap().removed.is_empty());
        assert!(!store.start_task(task.id).unwrap());
    }

    #[test]
    fn undo_is_all_or_nothing_and_stops_once_sending_starts() {
        let (mut store, inbox, _) = store();
        let mut hold = |uid| {
            let kind = store.trash_kind(ACCOUNT, inbox, &[uid]).unwrap();
            store.enqueue_held_task(ACCOUNT, &kind, 10).unwrap().id
        };
        let (first, second) = (hold(1), hold(2));
        assert!(store.start_task(first).unwrap());
        assert_eq!(store.undo_tasks(ACCOUNT, &[first, second]).unwrap(), None);
        assert_eq!(store.message_count(inbox).unwrap(), 1);
        assert!(store.task(second).unwrap().is_some());
        // Solo la deshace su propia cuenta.
        assert_eq!(store.undo_tasks("otra", &[second]).unwrap(), None);
        assert!(store.undo_tasks(ACCOUNT, &[second]).unwrap().is_some());
        assert_eq!(store.message_count(inbox).unwrap(), 2);
    }

    #[test]
    fn undo_does_not_reuse_identifiers_taken_meanwhile() {
        let (mut store, inbox, _) = store();
        let kind = store.trash_kind(ACCOUNT, inbox, &[3]).unwrap();
        let task = store.enqueue_held_task(ACCOUNT, &kind, 10).unwrap();
        // Llega un mensaje sin relación y ocupa los identificadores libres.
        let raw = b"Message-ID: <nuevo@cuelebre.test>\r\nSubject: Nuevo\r\n\r\nHola\r\n";
        let parsed = mime::parse(ACCOUNT, raw).unwrap();
        let state = RemoteState {
            uid: 4,
            ..RemoteState::default()
        };
        store
            .upsert_message(ACCOUNT, inbox, &state, &parsed, true)
            .unwrap();
        let threads = store.undo_tasks(ACCOUNT, &[task.id]).unwrap().unwrap();
        assert_eq!(store.uids(inbox).unwrap(), vec![1, 2, 3, 4]);
        assert_eq!(store.thread_messages(threads[0]).unwrap().len(), 1);
        assert_eq!(store.threads(ACCOUNT, None, 10, 0).unwrap().len(), 4);
    }

    #[test]
    fn a_failed_move_returns_its_messages_and_finished_tasks_keep_no_copy() {
        let (mut store, inbox, _) = store();
        let undo = |store: &Store, id: i64| -> String {
            store
                .conn
                .query_row("SELECT undo FROM task WHERE id = ?1", [id], |row| {
                    row.get(0)
                })
                .unwrap()
        };
        let failed = store.enqueue_trash(ACCOUNT, inbox, &[1]).unwrap();
        assert_ne!(undo(&store, failed.id), "[]");
        store.fail_task(failed.id, "no").unwrap();
        assert_eq!(store.message_count(inbox).unwrap(), 3);
        assert_eq!(undo(&store, failed.id), "[]");

        let done = store.enqueue_trash(ACCOUNT, inbox, &[1]).unwrap();
        store.complete_task(done.id).unwrap();
        assert_eq!(undo(&store, done.id), "[]");
        assert_eq!(store.undo_tasks(ACCOUNT, &[done.id]).unwrap(), None);
    }

    #[test]
    fn tasks_survive_closing_and_reopening_the_database() {
        let path = std::env::temp_dir().join(format!(
            "cuelebre-tareas-{}-{:?}.db",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        let kind = TaskKind::Delete {
            folder_id: 1,
            uids: vec![7],
        };
        {
            let mut store = Store::open(&path).unwrap();
            store
                .upsert_account(ACCOUNT, "ana@cuelebre.test", "")
                .unwrap();
            store
                .upsert_folder(ACCOUNT, "INBOX", None, None, true)
                .unwrap();
            store.enqueue_task(ACCOUNT, &kind).unwrap();
        }
        let store = Store::open(&path).unwrap();
        let due = store.due_tasks(ACCOUNT, 0).unwrap();
        assert_eq!((due.len(), &due[0].kind), (1, &kind));
        drop(store);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn a_folder_reset_cancels_its_pending_tasks() {
        let (mut store, inbox, _) = store();
        store.set_folder_sync_state(inbox, 1, None, None).unwrap();
        let task = store
            .enqueue_task(ACCOUNT, &mark_seen(inbox, &[1]))
            .unwrap();
        assert!(store.set_folder_sync_state(inbox, 2, None, None).unwrap());
        assert_eq!(
            store.task(task.id).unwrap().unwrap().state,
            TaskState::Failed
        );
    }

    #[test]
    fn pruning_only_removes_finished_tasks() {
        let (mut store, inbox, _) = store();
        let done = store
            .enqueue_task(ACCOUNT, &mark_seen(inbox, &[1]))
            .unwrap();
        let pending = store
            .enqueue_task(ACCOUNT, &mark_seen(inbox, &[2]))
            .unwrap();
        store.complete_task(done.id).unwrap();
        assert_eq!(store.prune_tasks(i64::MAX).unwrap(), 1);
        assert!(store.task(done.id).unwrap().is_none());
        assert!(store.task(pending.id).unwrap().is_some());
    }
}
