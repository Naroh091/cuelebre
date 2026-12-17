// SPDX-License-Identifier: GPL-3.0-only

//! Fase remota de las tareas: aplica en el servidor lo que el usuario ya ve hecho.
//!
//! Las tareas se guardan y aplican su efecto local al encolarlas
//! ([`cuelebre_core::task`]). Aquí se envían al servidor, en orden. Lo que
//! ocurre cuando falla depende del motivo:
//!
//! - El servidor responde que no (carpeta inexistente, orden rechazada): la
//!   tarea se da por perdida y su efecto local se deshace.
//! - Falla la conexión: la tarea se queda en la cola y se reintenta más tarde,
//!   con esperas crecientes y un número máximo de intentos.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cuelebre_core::Store;
use cuelebre_core::task::TaskKind;

use crate::imap::{ImapError, ImapSession};
use crate::sync::SyncError;

type Result<T> = std::result::Result<T, SyncError>;

/// Intentos tras los que una tarea se abandona aunque el fallo sea de conexión.
pub const MAX_ATTEMPTS: u32 = 8;
const RETRY_BASE: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_secs(60 * 60);
/// Las tareas terminadas se conservan este tiempo, para poder mostrarlas.
const KEEP_FINISHED: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Resultado de una pasada por la cola.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TaskRunReport {
    /// Aplicadas en el servidor.
    pub done: usize,
    /// Rechazadas o abandonadas; su efecto local se deshizo.
    pub failed: usize,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

/// Espera antes del siguiente intento: 30 s, 1 min, 2 min… hasta una hora.
pub fn retry_delay(attempts: u32) -> Duration {
    RETRY_BASE
        .saturating_mul(2u32.saturating_pow(attempts.min(16)))
        .min(RETRY_MAX)
}

/// Verdadero si el servidor entendió la orden y la rechazó: repetirla no sirve.
pub(crate) fn is_rejection(error: &SyncError) -> bool {
    use async_imap::error::Error;
    matches!(
        error,
        SyncError::Imap(ImapError::Protocol(Error::No(_) | Error::Bad(_)))
            | SyncError::Imap(ImapError::Unsupported(_))
            | SyncError::TaskFolderMissing
    )
}

/// Rutas de las carpetas de una tarea: origen y, si la hay, destino.
///
/// Se resuelven antes de hablar con el servidor porque el almacén no puede
/// cruzar un punto de espera.
fn folder_paths(store: &Store, kind: &TaskKind) -> Result<(String, Option<String>)> {
    let path = |folder_id: i64| -> Result<String> {
        Ok(store
            .folder(folder_id)?
            .ok_or(SyncError::TaskFolderMissing)?
            .path)
    };
    let destination = match kind {
        TaskKind::Move { destination_id, .. } => Some(path(*destination_id)?),
        _ => None,
    };
    Ok((path(kind.folder_id())?, destination))
}

async fn run_remote(
    session: &mut ImapSession,
    kind: &TaskKind,
    folder: &str,
    destination: Option<&str>,
) -> Result<()> {
    match (kind, destination) {
        (
            TaskKind::SetMark {
                uids, mark, value, ..
            },
            _,
        ) => {
            session
                .store_flag(folder, uids, mark.imap_name(), *value)
                .await?;
        }
        (TaskKind::Move { uids, .. }, Some(destination)) => {
            session.move_messages(folder, uids, destination).await?;
        }
        (TaskKind::Move { .. }, None) => return Err(SyncError::TaskFolderMissing),
        (TaskKind::Delete { uids, .. }, _) => {
            session.delete_messages(folder, uids).await?;
        }
    }
    Ok(())
}

/// Envía al servidor las tareas pendientes de una cuenta que ya toca intentar.
///
/// Un rechazo del servidor no detiene la pasada. Un fallo de conexión sí: la
/// tarea queda en la cola, se devuelve el error y quien llama decide cuándo
/// reconectar.
pub async fn run_due_tasks(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
) -> Result<TaskRunReport> {
    let mut report = TaskRunReport::default();
    for task in store.due_tasks(account_id, now())? {
        let outcome = match folder_paths(store, &task.kind) {
            Ok((folder, destination)) => {
                // El usuario puede haberla deshecho desde que se leyó la cola.
                if !store.start_task(task.id)? {
                    continue;
                }
                run_remote(session, &task.kind, &folder, destination.as_deref()).await
            }
            Err(error) => Err(error),
        };
        let Err(error) = outcome else {
            store.complete_task(task.id)?;
            report.done += 1;
            continue;
        };
        let message = error.to_string();
        if is_rejection(&error) || task.attempts + 1 >= MAX_ATTEMPTS {
            store.fail_task(task.id, &message)?;
            report.failed += 1;
            if is_rejection(&error) {
                continue;
            }
        } else {
            let wait = retry_delay(task.attempts).as_secs() as i64;
            store.retry_task(task.id, &message, now() + wait)?;
        }
        return Err(error);
    }
    store.prune_tasks(now() - KEEP_FINISHED.as_secs() as i64)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_grow_and_stop_at_an_hour() {
        assert_eq!(retry_delay(0), Duration::from_secs(30));
        assert_eq!(retry_delay(1), Duration::from_secs(60));
        assert_eq!(retry_delay(3), Duration::from_secs(240));
        assert_eq!(retry_delay(10), RETRY_MAX);
        assert_eq!(retry_delay(u32::MAX), RETRY_MAX);
    }

    #[test]
    fn only_server_refusals_count_as_rejections() {
        use async_imap::error::Error;
        let refused = SyncError::Imap(ImapError::Protocol(Error::No("no existe".into())));
        let dropped = SyncError::Imap(ImapError::Protocol(Error::ConnectionLost));
        assert!(is_rejection(&refused));
        assert!(is_rejection(&SyncError::TaskFolderMissing));
        assert!(!is_rejection(&dropped));
    }
}
