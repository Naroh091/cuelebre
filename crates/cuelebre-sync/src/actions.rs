// SPDX-License-Identifier: GPL-3.0-only

//! Acciones del usuario sobre el correo: marcar, mover y borrar.
//!
//! Cada acción aplica primero su efecto en el almacén local, para que la
//! interfaz responda al instante, y después en el servidor. Si el servidor
//! falla, el efecto local se deshace cuando es posible.
//!
//! Esto es el comportamiento de una tarea, sin la cola: todavía no se guardan
//! en disco ni se reintentan (COE-13).

use cuelebre_core::store::Folder;
use cuelebre_core::{FolderRole, MessageFlags, Store};

use crate::imap::ImapSession;
use crate::sync::SyncError;

type Result<T> = std::result::Result<T, SyncError>;

/// Una marca que el usuario puede poner o quitar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Leído.
    Seen,
    /// Destacado.
    Flagged,
}

impl Mark {
    fn imap_name(self) -> &'static str {
        match self {
            Self::Seen => "\\Seen",
            Self::Flagged => "\\Flagged",
        }
    }

    fn apply(self, flags: &mut MessageFlags, value: bool) {
        match self {
            Self::Seen => flags.seen = value,
            Self::Flagged => flags.flagged = value,
        }
    }
}

/// Qué ocurrió con los mensajes enviados a la papelera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrashOutcome {
    /// Se movieron a la papelera.
    Moved,
    /// Ya estaban en la papelera, o la cuenta no tiene: se borraron del todo.
    Deleted,
}

/// Pone o quita una marca en varios mensajes de una carpeta.
pub async fn set_mark(
    session: &mut ImapSession,
    store: &mut Store,
    folder: &Folder,
    uids: &[u32],
    mark: Mark,
    value: bool,
) -> Result<()> {
    // Efecto local, guardando el estado anterior por si hay que deshacer.
    let mut previous: Vec<(u32, MessageFlags)> = Vec::new();
    for &uid in uids {
        let Some(before) = store.flags(folder.id, uid)? else {
            continue;
        };
        let mut after = before;
        mark.apply(&mut after, value);
        if after != before {
            store.set_flags(folder.id, uid, after, None)?;
            previous.push((uid, before));
        }
    }

    let changed: Vec<u32> = previous.iter().map(|(uid, _)| *uid).collect();
    if let Err(error) = session
        .store_flag(&folder.path, &changed, mark.imap_name(), value)
        .await
    {
        for (uid, before) in previous {
            store.set_flags(folder.id, uid, before, None)?;
        }
        return Err(error.into());
    }
    Ok(())
}

/// Mueve mensajes a otra carpeta.
///
/// Desaparecen de la carpeta de origen al instante. En la de destino aparecen
/// con la siguiente sincronización, porque el servidor les asigna UID nuevos.
/// Si el servidor falla, la siguiente sincronización los devuelve al origen.
pub async fn move_messages(
    session: &mut ImapSession,
    store: &mut Store,
    folder: &Folder,
    uids: &[u32],
    destination: &Folder,
) -> Result<()> {
    if folder.id == destination.id {
        return Ok(());
    }
    store.delete_messages(folder.id, uids)?;
    session
        .move_messages(&folder.path, uids, &destination.path)
        .await?;
    Ok(())
}

/// Envía mensajes a la papelera, o los borra del todo si ya están en ella.
pub async fn trash(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
    folder: &Folder,
    uids: &[u32],
) -> Result<TrashOutcome> {
    let trash_folder = store
        .folders(account_id)?
        .into_iter()
        .find(|candidate| candidate.role == Some(FolderRole::Trash));
    match trash_folder {
        Some(trash_folder) if trash_folder.id != folder.id => {
            move_messages(session, store, folder, uids, &trash_folder).await?;
            Ok(TrashOutcome::Moved)
        }
        _ => {
            store.delete_messages(folder.id, uids)?;
            session.delete_messages(&folder.path, uids).await?;
            Ok(TrashOutcome::Deleted)
        }
    }
}
