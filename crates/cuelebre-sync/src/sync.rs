// SPDX-License-Identifier: GPL-3.0-only

//! Sincronización de una cuenta IMAP con el almacén local.
//!
//! Esta primera versión es deliberadamente simple: en cada pasada compara la
//! lista completa de UID y marcas de cada carpeta con lo guardado, y descarga
//! enteros los mensajes nuevos. Es correcta pero no óptima; la descarga por
//! ventanas, `CHANGEDSINCE` y QRESYNC llegan con COE-8.

use std::collections::{HashMap, HashSet};

use async_imap::types::Flag;
use cuelebre_core::store::{Folder, RemoteState, StoreError};
use cuelebre_core::{MessageFlags, Store, mime};
use futures::TryStreamExt;

use crate::imap::{ImapConfig, ImapError, ImapSession};

/// Mensajes que se piden al servidor en cada orden FETCH de cuerpos.
const BODY_BATCH: usize = 50;

/// Errores de sincronización.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Imap(#[from] ImapError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("la carpeta «{0}» no tiene UIDVALIDITY")]
    MissingUidValidity(String),
}

impl From<async_imap::error::Error> for SyncError {
    fn from(err: async_imap::error::Error) -> Self {
        Self::Imap(err.into())
    }
}

type Result<T> = std::result::Result<T, SyncError>;

/// Lo que cambió en una carpeta durante una pasada.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderReport {
    pub path: String,
    /// Mensajes nuevos descargados.
    pub added: usize,
    /// Mensajes cuyas marcas cambiaron en el servidor.
    pub flags_updated: usize,
    /// Mensajes que ya no están en el servidor.
    pub removed: usize,
    /// Verdadero si UIDVALIDITY cambió y la carpeta se descargó de nuevo.
    pub reset: bool,
    /// Verdadero si el servidor indicó que nada había cambiado y no se comparó.
    pub unchanged: bool,
}

/// Lo que cambió en una cuenta durante una pasada.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountReport {
    pub folders: Vec<FolderReport>,
    /// Carpetas locales borradas porque ya no existen en el servidor.
    pub folders_removed: usize,
}

impl AccountReport {
    /// Total de mensajes nuevos en todas las carpetas.
    pub fn added(&self) -> usize {
        self.folders.iter().map(|folder| folder.added).sum()
    }
}

fn flags_of<'a>(flags: impl Iterator<Item = Flag<'a>>) -> MessageFlags {
    let mut out = MessageFlags::default();
    for flag in flags {
        match flag {
            Flag::Seen => out.seen = true,
            Flag::Flagged => out.flagged = true,
            Flag::Answered => out.answered = true,
            Flag::Draft => out.draft = true,
            Flag::Deleted => out.deleted = true,
            _ => {}
        }
    }
    out
}

/// Escribe una lista ordenada de UID como conjunto IMAP: `1:3,7,9:10`.
fn uid_set(uids: &[u32]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut iter = uids.iter().copied();
    let Some(mut start) = iter.next() else {
        return String::new();
    };
    let mut end = start;
    let mut flush = |start: u32, end: u32| {
        parts.push(if start == end {
            start.to_string()
        } else {
            format!("{start}:{end}")
        });
    };
    for uid in iter {
        if uid == end + 1 {
            end = uid;
        } else {
            flush(start, end);
            start = uid;
            end = uid;
        }
    }
    flush(start, end);
    parts.join(",")
}

/// Iguala la lista local de carpetas con la del servidor.
pub async fn sync_folder_list(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
) -> Result<usize> {
    let remote = session.list_folders().await?;
    let remote_paths: HashSet<&str> = remote.iter().map(|folder| folder.path.as_str()).collect();
    let mut removed = 0;
    for local in store.folders(account_id)? {
        if !remote_paths.contains(local.path.as_str()) {
            store.delete_folder(local.id)?;
            removed += 1;
        }
    }
    for folder in &remote {
        store.upsert_folder(
            account_id,
            &folder.path,
            folder.delimiter.as_deref(),
            folder.role,
            folder.selectable,
        )?;
    }
    Ok(removed)
}

/// Iguala el contenido local de una carpeta con el del servidor.
pub async fn sync_folder(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
    folder: &Folder,
) -> Result<FolderReport> {
    let mut report = FolderReport {
        path: folder.path.clone(),
        ..FolderReport::default()
    };
    let condstore = session.has_capability("CONDSTORE");
    let mailbox = if condstore {
        session.session.select_condstore(&folder.path).await?
    } else {
        session.session.select(&folder.path).await?
    };
    let uid_validity = mailbox
        .uid_validity
        .ok_or_else(|| SyncError::MissingUidValidity(folder.path.clone()))?;

    // Atajo de CONDSTORE: mismo HIGHESTMODSEQ, mismo UIDNEXT y mismo número de
    // mensajes significa que no hay nada nuevo, cambiado ni borrado.
    let local_count = store.message_count(folder.id)?;
    if folder.uid_validity == Some(uid_validity)
        && mailbox.highest_modseq.is_some()
        && folder.highest_modseq == mailbox.highest_modseq
        && folder.uid_next == mailbox.uid_next
        && local_count == u64::from(mailbox.exists)
    {
        report.unchanged = true;
        return Ok(report);
    }

    report.reset = store.set_folder_sync_state(
        folder.id,
        uid_validity,
        folder
            .uid_next
            .filter(|_| folder.uid_validity == Some(uid_validity)),
        folder
            .highest_modseq
            .filter(|_| folder.uid_validity == Some(uid_validity)),
    )?;

    // Estado remoto completo: UID y marcas de todos los mensajes.
    let mut remote: HashMap<u32, (MessageFlags, Option<u64>)> = HashMap::new();
    if mailbox.exists > 0 {
        let items = if condstore {
            "(UID FLAGS MODSEQ)"
        } else {
            "(UID FLAGS)"
        };
        let mut stream = session.session.uid_fetch("1:*", items).await?;
        while let Some(fetch) = stream.try_next().await? {
            if let Some(uid) = fetch.uid {
                remote.insert(uid, (flags_of(fetch.flags()), fetch.modseq));
            }
        }
    }

    // Borrados: lo que está guardado y ya no existe en el servidor.
    let local_uids = store.uids(folder.id)?;
    let gone: Vec<u32> = local_uids
        .iter()
        .copied()
        .filter(|uid| !remote.contains_key(uid))
        .collect();
    report.removed = store.delete_messages(folder.id, &gone)?;

    // Marcas: se comparan con lo guardado para no reescribir lo que no cambió.
    let local_flags: HashMap<u32, MessageFlags> = store
        .messages(folder.id, u32::MAX, 0)?
        .into_iter()
        .map(|message| (message.uid, message.flags))
        .collect();
    for (uid, (flags, modseq)) in &remote {
        if local_flags.get(uid).is_some_and(|local| local != flags) {
            store.set_flags(folder.id, *uid, *flags, *modseq)?;
            report.flags_updated += 1;
        }
    }

    // Nuevos: se descargan enteros, por lotes, del más reciente al más antiguo
    // para que lo último que ha llegado aparezca primero.
    let mut new_uids: Vec<u32> = remote
        .keys()
        .copied()
        .filter(|uid| !local_flags.contains_key(uid))
        .collect();
    new_uids.sort_unstable();
    for batch in new_uids.rchunks(BODY_BATCH) {
        let mut stream = session
            .session
            .uid_fetch(
                uid_set(batch),
                "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[])",
            )
            .await?;
        let mut fetched = Vec::with_capacity(batch.len());
        while let Some(fetch) = stream.try_next().await? {
            fetched.push(fetch);
        }
        drop(stream);
        for fetch in fetched {
            let (Some(uid), Some(raw)) = (fetch.uid, fetch.body()) else {
                continue;
            };
            let Some(parsed) = mime::parse(account_id, raw) else {
                continue;
            };
            let state = RemoteState {
                uid,
                flags: flags_of(fetch.flags()),
                size: u64::from(fetch.size.unwrap_or(raw.len() as u32)),
                internal_date: fetch.internal_date().map(|date| date.timestamp()),
                modseq: remote.get(&uid).and_then(|(_, modseq)| *modseq),
            };
            store.upsert_message(account_id, folder.id, &state, &parsed, true)?;
            report.added += 1;
        }
    }

    store.set_folder_sync_state(
        folder.id,
        uid_validity,
        mailbox.uid_next,
        mailbox.highest_modseq,
    )?;
    Ok(report)
}

/// Sincroniza todas las carpetas seleccionables de una cuenta sobre una sesión abierta.
pub async fn sync_session(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
) -> Result<AccountReport> {
    let folders_removed = sync_folder_list(session, store, account_id).await?;
    let mut report = AccountReport {
        folders_removed,
        ..AccountReport::default()
    };
    for folder in store.folders(account_id)? {
        if folder.selectable {
            report
                .folders
                .push(sync_folder(session, store, account_id, &folder).await?);
        }
    }
    Ok(report)
}

/// Conecta, sincroniza la cuenta entera una vez y cierra la sesión.
pub async fn sync_account(
    config: &ImapConfig,
    store: &mut Store,
    account_id: &str,
) -> Result<AccountReport> {
    let mut session = ImapSession::connect(config).await?;
    let report = sync_session(&mut session, store, account_id).await?;
    session.logout().await?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uid_sets_are_compressed_into_ranges() {
        assert_eq!(uid_set(&[]), "");
        assert_eq!(uid_set(&[5]), "5");
        assert_eq!(uid_set(&[1, 2, 3, 7, 9, 10]), "1:3,7,9:10");
    }

    #[test]
    fn known_flags_are_mapped_and_others_ignored() {
        let flags = flags_of([Flag::Seen, Flag::Recent, Flag::Custom("$Junk".into())].into_iter());
        assert_eq!(
            flags,
            MessageFlags {
                seen: true,
                ..MessageFlags::default()
            }
        );
    }
}
