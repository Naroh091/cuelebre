// SPDX-License-Identifier: GPL-3.0-only

//! Búsqueda en el servidor: trae lo que cumple una consulta y aún no está
//! guardado, para que la búsqueda local lo encuentre.

use cuelebre_core::query::{Expr, Place, for_server};
use cuelebre_core::store::Folder;
use cuelebre_core::{FolderRole, Store};

use crate::imap::ImapSession;
use crate::sync::{SyncError, download};

/// Mensajes que se descargan de cada carpeta como mucho, los más recientes.
pub const MAX_PER_FOLDER: usize = 50;

const BATCH: usize = 25;

/// Carpetas en las que buscar. Sin lugar en la consulta, todas menos la
/// papelera, el correo no deseado y los borradores; en Gmail basta con «Todos».
fn folders_for(folders: Vec<Folder>, place: Option<&Place>, gmail: bool) -> Vec<Folder> {
    use FolderRole::{All, Archive, Drafts, Flagged, Important, Junk, Trash};
    let real =
        |folder: &Folder| folder.selectable && !matches!(folder.role, Some(Flagged | Important));
    let chosen: Vec<Folder> = match place {
        Some(Place::Everywhere) => folders.into_iter().filter(real).collect(),
        Some(Place::Role(Archive)) => folders
            .into_iter()
            .filter(|folder| matches!(folder.role, Some(Archive | All)))
            .collect(),
        Some(Place::Role(role)) => folders
            .into_iter()
            .filter(|folder| folder.role == Some(*role))
            .collect(),
        Some(Place::Named(name)) => {
            let name = name.to_lowercase();
            folders
                .into_iter()
                .filter(|folder| {
                    let path = folder.path.to_lowercase();
                    let last = folder
                        .delimiter
                        .as_deref()
                        .and_then(|delimiter| path.rsplit(delimiter).next())
                        .unwrap_or(&path);
                    path == name || last == name
                })
                .collect()
        }
        None => {
            let all: Vec<Folder> = folders
                .iter()
                .filter(|folder| gmail && folder.role == Some(All))
                .cloned()
                .collect();
            if all.is_empty() {
                folders
                    .into_iter()
                    .filter(|folder| {
                        real(folder) && !matches!(folder.role, Some(Trash | Junk | Drafts))
                    })
                    .collect()
            } else {
                all
            }
        }
    };
    chosen
        .into_iter()
        .filter(|folder| folder.selectable)
        .collect()
}

/// Busca en el servidor y guarda lo que falte. Avisa tras cada carpeta en la
/// que haya guardado algo y devuelve el total.
///
/// Lo que trae puede no cumplir la consulta del todo (el servidor busca a su
/// manera): quien llama vuelve a buscar en lo guardado, que es lo que manda.
pub async fn search_server(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
    query: &Expr,
    on_found: &mut impl FnMut(usize),
) -> Result<usize, SyncError> {
    let gmail = session.has_capability("X-GM-EXT-1");
    let Some(wanted) = for_server(query, gmail) else {
        return Ok(0);
    };
    let mut total = 0;
    for folder in folders_for(store.folders(account_id)?, wanted.place.as_ref(), gmail) {
        // EXAMINE: buscar no debe cambiar nada en el servidor.
        let mailbox = session.session.examine(&folder.path).await?;
        // Si la carpeta se ha renumerado, la sincronización la pone al día antes.
        if folder.uid_validity.is_none() || mailbox.uid_validity != folder.uid_validity {
            continue;
        }
        let mut found: Vec<u32> = session
            .session
            .uid_search(&wanted.criteria)
            .await?
            .into_iter()
            .collect();
        found.sort_unstable_by(|a, b| b.cmp(a));
        found.truncate(MAX_PER_FOLDER);
        let removed = store.protected_uids(folder.id)?.removed;
        let mut missing = store.missing_uids(folder.id, &found)?;
        missing.retain(|uid| !removed.contains(uid));
        missing.sort_unstable();
        let mut added = 0;
        for batch in missing.rchunks(BATCH) {
            added += download(session, store, account_id, folder.id, batch, |_| None).await?;
        }
        // También lo que ya estaba: al llegar correo nuevo no debe perderse.
        store.keep_messages(folder.id, &found)?;
        if added > 0 {
            total += added;
            on_found(added);
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: i64, path: &str, role: Option<FolderRole>) -> Folder {
        Folder {
            id,
            account_id: "a".into(),
            path: path.into(),
            delimiter: Some("/".into()),
            role,
            selectable: true,
            uid_validity: Some(1),
            uid_next: None,
            highest_modseq: None,
        }
    }

    fn all() -> Vec<Folder> {
        vec![
            folder(1, "INBOX", Some(FolderRole::Inbox)),
            folder(2, "Papelera", Some(FolderRole::Trash)),
            folder(3, "Spam", Some(FolderRole::Junk)),
            folder(4, "Proyectos/Lanzamiento", None),
            folder(5, "Todos", Some(FolderRole::All)),
            folder(6, "Destacados", Some(FolderRole::Flagged)),
            folder(7, "Borradores", Some(FolderRole::Drafts)),
        ]
    }

    fn ids(place: Option<Place>, gmail: bool) -> Vec<i64> {
        folders_for(all(), place.as_ref(), gmail)
            .iter()
            .map(|folder| folder.id)
            .collect()
    }

    #[test]
    fn trash_and_spam_are_searched_only_when_asked() {
        assert_eq!(ids(None, false), [1, 4, 5]);
        assert_eq!(ids(None, true), [5]);
        assert_eq!(ids(Some(Place::Role(FolderRole::Trash)), true), [2]);
        assert_eq!(ids(Some(Place::Everywhere), false), [1, 2, 3, 4, 5, 7]);
        assert_eq!(ids(Some(Place::Named("lanzamiento".into())), false), [4]);
        assert_eq!(
            ids(Some(Place::Named("lanza".into())), false),
            Vec::<i64>::new()
        );
        assert_eq!(ids(Some(Place::Role(FolderRole::Archive)), false), [5]);
    }
}
