// SPDX-License-Identifier: GPL-3.0-only

//! Sube los borradores al servidor y borra de él los que sobran.
//!
//! Cada versión se sube entera y después se borra la anterior, en ese orden:
//! si la conexión se corta en medio hay dos copias un rato, pero nunca ninguna.

use cuelebre_core::store::Account;
use cuelebre_core::{Address, Draft, FolderRole, NewAttachment, Store};

use crate::imap::ImapSession;
use crate::smtp::{self, OutgoingAttachment, OutgoingMessage};
use crate::sync::SyncError;
use crate::tasks::is_rejection;

type Result<T> = std::result::Result<T, SyncError>;

/// El mensaje que sale de un borrador. Las direcciones a medias se omiten.
pub fn outgoing(
    account: &Account,
    draft: Draft,
    attachments: Vec<NewAttachment>,
) -> OutgoingMessage {
    let valid = |list: Vec<Address>| list.into_iter().filter(Address::looks_valid).collect();
    OutgoingMessage {
        from: Some(Address {
            name: Some(account.display_name.clone())
                .filter(|name| !name.is_empty() && *name != account.email),
            email: account.email.clone(),
        }),
        to: valid(draft.content.to),
        cc: valid(draft.content.cc),
        bcc: valid(draft.content.bcc),
        subject: draft.content.subject,
        text: draft.content.text,
        html: draft.content.html.map(|html| {
            format!("<!doctype html><html><head><meta charset=\"utf-8\"></head><body>{html}</body></html>")
        }),
        in_reply_to: draft.content.in_reply_to,
        references: draft.content.references,
        attachments: attachments
            .into_iter()
            .map(|attachment| OutgoingAttachment {
                filename: attachment.filename,
                content_type: attachment.content_type,
                content_id: attachment.content_id,
                data: attachment.data,
            })
            .collect(),
    }
}

/// Pone al día en el servidor los borradores de una cuenta.
///
/// Un rechazo del servidor no detiene la pasada: el borrador sigue guardado en
/// este equipo. Un fallo de conexión sí, y se reintenta al reconectar.
pub async fn run_due_drafts(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
) -> Result<()> {
    let due = store.due_drafts(account_id)?;
    if due.is_empty() {
        return Ok(());
    }
    let Some(account) = store.account(account_id)? else {
        return Ok(());
    };
    let folders = store.folders(account_id)?;
    let path = |role| {
        folders
            .iter()
            .find(|folder| folder.role == Some(role) && folder.selectable)
            .map(|folder| folder.path.clone())
    };
    // Sin carpeta de borradores, los de esta cuenta viven solo en este equipo.
    let Some(folder) = path(FolderRole::Drafts) else {
        return Ok(());
    };
    let gmail_trash = path(FolderRole::Trash).filter(|_| session.has_capability("X-GM-EXT-1"));

    for id in due {
        let message_id = smtp::new_message_id(&Address {
            name: None,
            email: account.email.clone(),
        });
        if let Some(draft) = store.begin_draft_upload(id, &message_id)? {
            let revision = draft.revision;
            let attachments = store.draft_attachment_contents(id)?;
            let raw = match smtp::draft(&outgoing(&account, draft, attachments), &message_id) {
                Ok(raw) => raw,
                Err(_) => {
                    store.reject_draft_upload(id, &message_id)?;
                    continue;
                }
            };
            let appended = session
                .append(&folder, &raw, &["\\Seen", "\\Draft"])
                .await
                .map_err(SyncError::from);
            match appended {
                Ok(()) => store.finish_draft_upload(id, revision, &message_id)?,
                Err(error) if is_rejection(&error) => {
                    store.reject_draft_upload(id, &message_id)?;
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
        for copy in store.stale_draft_copies(id)? {
            let deleted = session
                .delete_by_message_id(&folder, &copy, gmail_trash.as_deref())
                .await
                .map_err(SyncError::from);
            if let Err(error) = deleted
                && !is_rejection(&error)
            {
                return Err(error);
            }
            store.forget_draft_copy(id, &copy)?;
        }
    }
    store.remove_finished_drafts()?;
    Ok(())
}
