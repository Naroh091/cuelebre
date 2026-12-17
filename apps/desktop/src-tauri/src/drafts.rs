// SPDX-License-Identifier: GPL-3.0-only

//! Redacción: borradores, sus adjuntos, envío y sugerencia de direcciones.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use cuelebre_core::{
    Address, Draft, DraftAttachment, DraftContent, DraftMode, FolderRole, NewAttachment,
};
use serde::{Deserialize, Serialize};
use tauri::ipc::{InvokeBody, Request};
use tauri::{AppHandle, State};

use crate::AppState;
use crate::attachments::{contents, safe_name};
use crate::commands::{CommandResult, connection, text, with_store};

/// Lo que pueden ocupar juntos los adjuntos de un mensaje. Es el límite de
/// Gmail y de la mayoría de servidores.
const MAX_ATTACHMENTS: u64 = 25 * 1024 * 1024;
const GONE: &str = "ese borrador ya no existe";

/// Lo que hay escrito en el redactor.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftInput {
    account_id: String,
    mode: DraftMode,
    to: Vec<Address>,
    cc: Vec<Address>,
    bcc: Vec<Address>,
    subject: String,
    text: String,
    /// Mensaje al que se responde. Solo se mira al guardarlo por primera vez.
    reply_to_message_id: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftFile {
    id: i64,
    filename: String,
    content_type: String,
    size: u64,
}

impl From<DraftAttachment> for DraftFile {
    fn from(attachment: DraftAttachment) -> Self {
        Self {
            id: attachment.id,
            filename: attachment.filename,
            content_type: attachment.content_type,
            size: attachment.size,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftView {
    id: i64,
    account_id: String,
    mode: DraftMode,
    to: Vec<Address>,
    cc: Vec<Address>,
    bcc: Vec<Address>,
    subject: String,
    text: String,
    files: Vec<DraftFile>,
    updated_at: i64,
    /// Viene con formato de otro programa, que aquí se perdería al cambiarlo.
    formatted: bool,
}

fn view(draft: Draft, formatted: bool) -> DraftView {
    DraftView {
        id: draft.id,
        account_id: draft.account_id,
        mode: draft.content.mode,
        to: draft.content.to,
        cc: draft.content.cc,
        bcc: draft.content.bcc,
        subject: draft.content.subject,
        text: draft.content.text,
        files: draft.attachments.into_iter().map(Into::into).collect(),
        updated_at: draft.updated_at,
        formatted,
    }
}

/// Borradores que todavía no se ven en la carpeta del servidor.
#[tauri::command(async)]
pub fn list_local_drafts(
    state: State<'_, AppState>,
    account_id: String,
) -> CommandResult<Vec<DraftView>> {
    with_store(&state, |store| {
        Ok(store
            .unsynced_drafts(&account_id)?
            .into_iter()
            .map(|draft| view(draft, false))
            .collect())
    })
}

/// Guarda en este equipo lo escrito. Devuelve el identificador del borrador.
#[tauri::command(async)]
pub fn save_draft(
    state: State<'_, AppState>,
    draft_id: Option<i64>,
    draft: DraftInput,
) -> CommandResult<i64> {
    let id = with_store(&state, |store| {
        // Una respuesta solo puede referirse a un mensaje de la misma cuenta.
        let reply = match draft.reply_to_message_id {
            Some(id) => store
                .reply_context(id)?
                .filter(|context| context.account_id == draft.account_id),
            None => None,
        };
        let (in_reply_to, references) = reply
            .map(|context| (context.message_id, context.references))
            .unwrap_or_default();
        store.save_draft(
            draft_id,
            &draft.account_id,
            &DraftContent {
                mode: draft.mode,
                to: draft.to,
                cc: draft.cc,
                bcc: draft.bcc,
                subject: draft.subject,
                text: draft.text,
                in_reply_to,
                references,
            },
        )
    })?;
    // Si ha cambiado de cuenta, el anterior hay que borrarlo de su servidor.
    if let Some(previous) = draft_id.filter(|previous| *previous != id) {
        wake(&state, previous);
    }
    Ok(id)
}

/// Abre para editarlo un borrador que está entre los mensajes sincronizados.
#[tauri::command]
pub async fn open_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: i64,
) -> CommandResult<DraftView> {
    let local = with_store(&state, |store| {
        match store.draft_of_message(message_id)? {
            Some(id) => store.reopen_draft(id),
            None => Ok(None),
        }
    })?;
    if let Some(draft) = local {
        return Ok(view(draft, false));
    }
    let remote = with_store(&state, |store| store.remote_draft(message_id))?.ok_or(GONE)?;
    let files = contents(&app, &state, message_id, false).await?;
    let draft = with_store(&state, |store| {
        // Mientras se descargaban los adjuntos puede haberse abierto ya.
        let id = match store.draft_of_message(message_id)? {
            Some(id) => id,
            None => store.import_draft(
                &remote.account_id,
                &remote.content,
                &files,
                remote.message_id.as_deref(),
            )?,
        };
        store.reopen_draft(id)
    })?
    .ok_or(GONE)?;
    Ok(view(draft, remote.formatted))
}

/// Vuelve a abrir un borrador de este equipo.
#[tauri::command(async)]
pub fn resume_draft(state: State<'_, AppState>, draft_id: i64) -> CommandResult<DraftView> {
    let draft = with_store(&state, |store| store.reopen_draft(draft_id))?.ok_or(GONE)?;
    Ok(view(draft, false))
}

/// Avisa a la cuenta de un borrador de que tiene algo que hacer.
fn wake(state: &AppState, draft_id: i64) {
    if let Ok(Some(draft)) = with_store(state, |store| store.draft(draft_id)) {
        state.status.wake(&draft.account_id);
    }
}

/// Sube al servidor lo guardado hasta ahora, sin dejar de escribir.
#[tauri::command(async)]
pub fn release_draft(state: State<'_, AppState>, draft_id: i64) -> CommandResult<()> {
    with_store(&state, |store| store.release_draft(draft_id))?;
    wake(&state, draft_id);
    Ok(())
}

/// Deja de escribir y conserva el borrador.
#[tauri::command(async)]
pub fn close_draft(state: State<'_, AppState>, draft_id: i64) -> CommandResult<()> {
    with_store(&state, |store| store.close_draft(draft_id))?;
    wake(&state, draft_id);
    Ok(())
}

/// Borra un borrador de este equipo y del servidor.
#[tauri::command(async)]
pub fn discard_draft(state: State<'_, AppState>, draft_id: i64) -> CommandResult<()> {
    with_store(&state, |store| store.discard_draft(draft_id))?;
    wake(&state, draft_id);
    Ok(())
}

/// Comprueba que cabe y guarda un adjunto.
fn attach(
    state: &AppState,
    draft_id: i64,
    files: Vec<NewAttachment>,
) -> CommandResult<Vec<DraftFile>> {
    let used: u64 = with_store(state, |store| store.draft(draft_id))?
        .ok_or(GONE)?
        .attachments
        .iter()
        .map(|attachment| attachment.size)
        .sum();
    let added: u64 = files.iter().map(|file| file.data.len() as u64).sum();
    if used + added > MAX_ATTACHMENTS {
        return Err("los adjuntos de un mensaje no pueden pasar de 25 MB en total".into());
    }
    with_store(state, |store| {
        let mut saved = Vec::new();
        for file in &files {
            saved.extend(store.add_draft_attachment(draft_id, file)?.map(Into::into));
        }
        Ok(saved)
    })
}

/// Tipo de contenido que se puede escribir tal cual en una cabecera.
fn clean_type(value: Option<&str>) -> String {
    value
        .filter(|value| {
            value.split('/').count() == 2
                && value.split('/').all(|part| {
                    !part.is_empty()
                        && part
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "!#$&^_.+-".contains(c))
                })
        })
        .unwrap_or("application/octet-stream")
        .to_lowercase()
}

/// Datos que acompañan a un fichero, escritos como una consulta de URL.
fn file_details(header: &str) -> HashMap<String, String> {
    tauri::Url::parse(&format!("fichero:?{header}"))
        .map(|url| url.query_pairs().into_owned().collect())
        .unwrap_or_default()
}

/// Añade un fichero. Su contenido llega como cuerpo de la petición y sus datos
/// (`draft`, `name`, `type`) en la cabecera `x-file`.
#[tauri::command(async)]
pub fn attach_file(state: State<'_, AppState>, request: Request<'_>) -> CommandResult<DraftFile> {
    let InvokeBody::Raw(data) = request.body() else {
        return Err("no se ha recibido el fichero".into());
    };
    let details = file_details(
        request
            .headers()
            .get("x-file")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default(),
    );
    let draft_id = details
        .get("draft")
        .and_then(|id| id.parse().ok())
        .ok_or(GONE)?;
    let file = NewAttachment {
        filename: safe_name(details.get("name").map(String::as_str)),
        content_type: clean_type(details.get("type").map(String::as_str)),
        data: data.clone(),
    };
    attach(&state, draft_id, vec![file])?
        .pop()
        .ok_or_else(|| GONE.into())
}

/// Añade los adjuntos de otro mensaje, para reenviarlo entero.
#[tauri::command]
pub async fn attach_from_message(
    app: AppHandle,
    state: State<'_, AppState>,
    draft_id: i64,
    message_id: i64,
) -> CommandResult<Vec<DraftFile>> {
    let files = contents(&app, &state, message_id, true).await?;
    attach(&state, draft_id, files)
}

#[tauri::command(async)]
pub fn detach_file(state: State<'_, AppState>, draft_id: i64, file_id: i64) -> CommandResult<()> {
    with_store(&state, |store| {
        store.remove_draft_attachment(draft_id, file_id)
    })?;
    Ok(())
}

/// Qué pasó con un envío que sí salió.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendReport {
    /// Aviso para el usuario: el mensaje se envió, pero algo secundario falló.
    warning: Option<String>,
}

/// Envía un borrador, guarda su copia en «Enviados» y lo quita de borradores.
///
/// Si el envío falla no se ha enviado nada, se devuelve el motivo y el borrador
/// sigue guardado. Si el envío sale pero la copia no se puede guardar, se avisa
/// sin dar error.
#[tauri::command]
pub async fn send_draft(state: State<'_, AppState>, draft_id: i64) -> CommandResult<SendReport> {
    use cuelebre_sync::imap::ImapSession;

    // Todo lo que sale de la base de datos se lee antes de esperar a la red.
    let (draft, files) = with_store(&state, |store| {
        Ok((
            store.draft(draft_id)?,
            store.draft_attachment_contents(draft_id)?,
        ))
    })?;
    let draft = draft.filter(|draft| !draft.closed).ok_or(GONE)?;
    let recipients: Vec<&Address> = [&draft.content.to, &draft.content.cc, &draft.content.bcc]
        .into_iter()
        .flatten()
        .collect();
    if let Some(bad) = recipients.iter().find(|address| !address.looks_valid()) {
        return Err(format!(
            "«{}» no es una dirección de correo válida",
            bad.email
        ));
    }
    if recipients.is_empty() {
        return Err("el mensaje no tiene destinatarios".into());
    }
    let (account, sent_folder) = with_store(&state, |store| {
        let sent_folder = store
            .folders(&draft.account_id)?
            .into_iter()
            .find(|folder| folder.role == Some(FolderRole::Sent))
            .map(|folder| folder.path);
        Ok((store.account(&draft.account_id)?, sent_folder))
    })?;
    let account = account.ok_or("la cuenta ya no existe")?;

    let (settings, auth) = connection(&state, &account.id).await?;
    let message = cuelebre_sync::drafts::outgoing(&account, draft, files);
    let sent = cuelebre_sync::smtp::send(&settings.smtp_config(auth.clone()), &message)
        .await
        .map_err(|error| format!("no se pudo enviar: {error}"))?;

    let mut warning = None;
    if let Err(error) = with_store(&state, |store| store.discard_draft(draft_id)) {
        warning = Some(format!(
            "El mensaje se envió, pero sigue en «Borradores»: {error}"
        ));
    }
    // Gmail guarda él solo la copia de lo que se envía por su SMTP.
    if account.provider != "gmail" {
        let saved = match sent_folder {
            Some(folder) => async {
                let mut session = ImapSession::connect(&settings.imap_config(auth)).await?;
                session.append(&folder, &sent.raw, &["\\Seen"]).await?;
                session.logout().await
            }
            .await
            .map_err(text),
            None => Err("la cuenta no tiene carpeta de enviados".to_owned()),
        };
        if let Err(error) = saved {
            warning = Some(format!(
                "El mensaje se envió, pero no se pudo guardar la copia en «Enviados»: {error}"
            ));
        }
    }
    state.status.wake(&account.id);
    Ok(SendReport { warning })
}

/// Personas que encajan con lo que se está escribiendo en un campo de direcciones.
#[tauri::command(async)]
pub fn suggest_addresses(
    state: State<'_, AppState>,
    text: String,
    limit: u32,
) -> CommandResult<Vec<Address>> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);
    with_store(&state, |store| {
        store.suggest_addresses(&text, now, limit.min(50))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types_cannot_carry_headers() {
        assert_eq!(clean_type(Some("Image/PNG")), "image/png");
        for bad in [
            None,
            Some(""),
            Some("texto"),
            Some("a/b/c"),
            Some("text/plain\r\nBcc: x@x.test"),
            Some("text/plain; charset=x"),
        ] {
            assert_eq!(clean_type(bad), "application/octet-stream");
        }
    }

    #[test]
    fn file_details_survive_the_header() {
        // Lo que produce `new URLSearchParams({...}).toString()`.
        let details = file_details("draft=7&name=a%C3%B1o+1%2B%262.pdf&type=application%2Fpdf");
        assert_eq!(details["draft"], "7");
        assert_eq!(details["name"], "año 1+&2.pdf");
        assert_eq!(details["type"], "application/pdf");
        assert!(file_details("").is_empty());
    }
}
