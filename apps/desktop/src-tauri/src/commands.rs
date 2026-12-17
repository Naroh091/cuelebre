// SPDX-License-Identifier: GPL-3.0-only

//! Órdenes que la interfaz puede invocar.
//!
//! Todas devuelven sus errores como texto en español, listo para mostrar.

use std::time::Duration;

use cuelebre_core::store::{Folder, MessageDetail, ThreadSummary};
use cuelebre_core::{Address, FolderRole, Mark, MessageFlags, Store, TaskKind};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::AppState;
use crate::sync::SyncStatus;

/// Tiempo para deshacer antes de que una orden salga hacia el servidor. El aviso
/// de la interfaz (`UNDO_MS` en `app.svelte.ts`) dura algo menos.
const UNDO_WINDOW: Duration = Duration::from_secs(10);

pub type CommandResult<T> = Result<T, String>;

pub fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Ejecuta algo con la conexión de la interfaz.
pub fn with_store<T>(
    state: &AppState,
    run: impl FnOnce(&mut Store) -> Result<T, cuelebre_core::StoreError>,
) -> CommandResult<T> {
    let mut store = state.store.lock().map_err(text)?;
    run(&mut store).map_err(text)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    id: String,
    email: String,
    display_name: String,
    provider: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderView {
    id: i64,
    account_id: String,
    path: String,
    /// Último tramo de la ruta, que es lo que se enseña.
    name: String,
    role: Option<FolderRole>,
    selectable: bool,
    total: u64,
    unread: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadView {
    id: i64,
    account_id: String,
    subject: String,
    snippet: String,
    first_date: Option<i64>,
    last_date: Option<i64>,
    message_count: u32,
    unread_count: u32,
    flagged_count: u32,
    attachment_count: u32,
    participants: Vec<Address>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentView {
    /// Posición de la parte dentro del mensaje, para pedir su contenido.
    index: u32,
    filename: Option<String>,
    content_type: String,
    size: u64,
    inline: bool,
    /// Verdadero si se puede abrir con el programa del sistema.
    openable: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    id: i64,
    folder_id: i64,
    uid: u32,
    subject: String,
    snippet: String,
    date: Option<i64>,
    from: Vec<Address>,
    to: Vec<Address>,
    cc: Vec<Address>,
    reply_to: Vec<Address>,
    flags: MessageFlags,
    attachments: Vec<AttachmentView>,
    text: Option<String>,
    html: Option<String>,
}

fn folder_view(store: &Store, folder: Folder) -> Result<FolderView, cuelebre_core::StoreError> {
    let (total, unread) = store.folder_counts(folder.id)?;
    let name = folder
        .delimiter
        .as_deref()
        .filter(|delimiter| !delimiter.is_empty())
        .and_then(|delimiter| folder.path.rsplit(delimiter).next())
        .unwrap_or(&folder.path)
        .to_owned();
    Ok(FolderView {
        id: folder.id,
        account_id: folder.account_id,
        path: folder.path,
        name,
        role: folder.role,
        selectable: folder.selectable,
        total,
        unread,
    })
}

fn thread_views(
    store: &Store,
    account_id: &str,
    threads: Vec<ThreadSummary>,
) -> Result<Vec<ThreadView>, cuelebre_core::StoreError> {
    threads
        .into_iter()
        .map(|thread| {
            Ok(ThreadView {
                participants: store.thread_participants(thread.id)?,
                id: thread.id,
                account_id: account_id.to_owned(),
                subject: thread.subject,
                snippet: thread.snippet,
                first_date: thread.first_date,
                last_date: thread.last_date,
                message_count: thread.message_count,
                unread_count: thread.unread_count,
                flagged_count: thread.flagged_count,
                attachment_count: thread.attachment_count,
            })
        })
        .collect()
}

fn message_view(detail: MessageDetail) -> MessageView {
    MessageView {
        id: detail.summary.id,
        folder_id: detail.summary.folder_id,
        uid: detail.summary.uid,
        subject: detail.summary.subject,
        snippet: detail.summary.snippet,
        date: detail.summary.date,
        from: detail.summary.from,
        to: detail.to,
        cc: detail.cc,
        reply_to: detail.reply_to,
        flags: detail.summary.flags,
        attachments: detail
            .attachments
            .into_iter()
            .map(|attachment| AttachmentView {
                index: attachment.part_index,
                openable: crate::attachments::is_openable(attachment.filename.as_deref()),
                filename: attachment.filename,
                content_type: attachment.content_type,
                size: attachment.size,
                inline: attachment.inline,
            })
            .collect(),
        text: detail.text,
        html: detail.html,
    }
}

#[tauri::command(async)]
pub fn list_accounts(state: State<'_, AppState>) -> CommandResult<Vec<AccountView>> {
    with_store(&state, |store| {
        Ok(store
            .accounts()?
            .into_iter()
            .map(|account| AccountView {
                id: account.id,
                email: account.email,
                display_name: account.display_name,
                provider: account.provider,
            })
            .collect())
    })
}

#[tauri::command(async)]
pub fn list_folders(
    state: State<'_, AppState>,
    account_id: String,
) -> CommandResult<Vec<FolderView>> {
    with_store(&state, |store| {
        store
            .folders(&account_id)?
            .into_iter()
            .map(|folder| folder_view(store, folder))
            .collect()
    })
}

#[tauri::command(async)]
pub fn list_threads(
    state: State<'_, AppState>,
    account_id: String,
    folder_id: Option<i64>,
    limit: u32,
    offset: u32,
) -> CommandResult<Vec<ThreadView>> {
    with_store(&state, |store| {
        let threads = store.threads(&account_id, folder_id, limit.min(200), offset)?;
        thread_views(store, &account_id, threads)
    })
}

/// Mensajes de un hilo. `folder_id` es la carpeta que el usuario está mirando:
/// si un mensaje tiene copia en ella, se devuelve esa.
#[tauri::command(async)]
pub fn get_thread(
    state: State<'_, AppState>,
    thread_id: i64,
    folder_id: Option<i64>,
) -> CommandResult<Vec<MessageView>> {
    with_store(&state, |store| {
        Ok(store
            .thread_details(thread_id, folder_id)?
            .into_iter()
            .map(message_view)
            .collect())
    })
}

#[tauri::command(async)]
pub fn search_threads(
    state: State<'_, AppState>,
    account_id: String,
    query: String,
    limit: u32,
) -> CommandResult<Vec<ThreadView>> {
    with_store(&state, |store| {
        let threads = store.search_threads(&account_id, &query, limit.min(200))?;
        thread_views(store, &account_id, threads)
    })
}

#[tauri::command(async)]
pub fn set_mark(
    state: State<'_, AppState>,
    account_id: String,
    folder_id: i64,
    uids: Vec<u32>,
    mark: Mark,
    value: bool,
) -> CommandResult<()> {
    with_store(&state, |store| {
        store.enqueue_task(
            &account_id,
            &TaskKind::SetMark {
                folder_id,
                uids,
                mark,
                value,
            },
        )?;
        Ok(())
    })?;
    state.status.wake(&account_id);
    Ok(())
}

#[tauri::command(async)]
pub fn trash_messages(
    state: State<'_, AppState>,
    account_id: String,
    folder_id: i64,
    uids: Vec<u32>,
) -> CommandResult<i64> {
    enqueue_undoable(&state, &account_id, |store| {
        store.trash_kind(&account_id, folder_id, &uids)
    })
}

/// Deshace tareas recién encoladas. Devuelve los hilos recuperados, o nulo si
/// ya han salido hacia el servidor.
#[tauri::command(async)]
pub fn undo_tasks(
    state: State<'_, AppState>,
    account_id: String,
    task_ids: Vec<i64>,
) -> CommandResult<Option<Vec<i64>>> {
    with_store(&state, |store| store.undo_tasks(&account_id, &task_ids))
}

/// Encola una tarea que quita mensajes de una carpeta y devuelve su
/// identificador. Las que se pueden deshacer esperan [`UNDO_WINDOW`] antes de
/// enviarse; un borrado definitivo, que ya se ha confirmado, sale enseguida.
fn enqueue_undoable(
    state: &AppState,
    account_id: &str,
    kind: impl FnOnce(&Store) -> Result<TaskKind, cuelebre_core::StoreError>,
) -> CommandResult<i64> {
    let (task, held) = with_store(state, |store| {
        let kind = kind(store)?;
        let held = !matches!(kind, TaskKind::Delete { .. });
        let seconds = if held {
            UNDO_WINDOW.as_secs() as u32
        } else {
            0
        };
        Ok((store.enqueue_held_task(account_id, &kind, seconds)?, held))
    })?;
    if held {
        let (status, account_id) = (state.status.clone(), account_id.to_owned());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(UNDO_WINDOW).await;
            status.wake(&account_id);
        });
    } else {
        state.status.wake(account_id);
    }
    Ok(task.id)
}

#[tauri::command(async)]
pub fn move_messages(
    state: State<'_, AppState>,
    account_id: String,
    folder_id: i64,
    uids: Vec<u32>,
    destination_id: i64,
) -> CommandResult<i64> {
    if folder_id == destination_id {
        return Err("El mensaje ya está en esa carpeta.".to_owned());
    }
    enqueue_undoable(&state, &account_id, |_| {
        Ok(TaskKind::Move {
            folder_id,
            uids,
            destination_id,
        })
    })
}

#[tauri::command(async)]
pub fn sync_status(state: State<'_, AppState>) -> CommandResult<Vec<SyncStatus>> {
    Ok(state.status.all())
}

/// Verdadero si la aplicación tiene los datos necesarios para iniciar sesión
/// con Google. Mientras no los lleve dentro, llegan por variables de entorno.
#[tauri::command(async)]
pub fn can_add_gmail_account() -> bool {
    crate::sync::google_client().is_some()
}

/// Abre el navegador para iniciar sesión con Google, guarda la cuenta y
/// empieza a sincronizarla. Tarda lo que el usuario tarde en el navegador.
#[tauri::command]
pub async fn add_gmail_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<AccountView> {
    let client = crate::sync::google_client().ok_or(
        "Faltan los datos de la aplicación de Google (CUELEBRE_GOOGLE_CLIENT_ID). \
         Consulta docs/gmail-oauth.md.",
    )?;
    let (email, settings) = cuelebre_sync::account::login_gmail(
        &client,
        None,
        &cuelebre_sync::account::Keychain,
        std::time::Duration::from_secs(5 * 60),
        cuelebre_sync::account::open_in_browser,
    )
    .await
    .map_err(text)?;
    let settings = settings.to_json().map_err(text)?;
    let account = with_store(&state, |store| {
        let already_there = store.account(&email)?.is_some();
        store.upsert_account(&email, &email, "")?;
        store.set_account_settings(&email, "gmail", &settings)?;
        Ok((store.account(&email)?, already_there))
    })?;
    let (Some(account), already_there) = account else {
        return Err("no se pudo guardar la cuenta".into());
    };
    // Una cuenta que ya existía conserva su hilo de sincronización.
    if !already_there {
        crate::sync::spawn(
            app,
            state.db_path.clone(),
            account.clone(),
            state.status.clone(),
        );
    }
    Ok(AccountView {
        id: account.id,
        email: account.email,
        display_name: account.display_name,
        provider: account.provider,
    })
}

/// Quita una cuenta de este equipo: su correo guardado y sus credenciales.
/// No borra nada en el servidor.
#[tauri::command(async)]
pub fn remove_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account_id: String,
) -> CommandResult<()> {
    use cuelebre_sync::account::SecretStore;
    cuelebre_sync::account::Keychain
        .delete(&account_id)
        .map_err(text)?;
    with_store(&state, |store| store.delete_account(&account_id))?;
    state.status.forget(&account_id);
    crate::attachments::forget_account(&app, &account_id);
    Ok(())
}

/// Deja en el registro del programa un fallo ocurrido en la interfaz. El texto
/// viene de la webview: se recorta y se le quitan los saltos de línea.
#[tauri::command(async)]
pub fn report_ui_error(message: String) {
    let line: String = message
        .chars()
        .filter(|c| !c.is_control())
        .take(2000)
        .collect();
    eprintln!("[interfaz] {line}");
}

/// Un mensaje escrito en la interfaz, listo para enviar.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    account_id: String,
    to: Vec<Address>,
    #[serde(default)]
    cc: Vec<Address>,
    #[serde(default)]
    bcc: Vec<Address>,
    subject: String,
    text: String,
    /// Mensaje al que se responde, si es una respuesta.
    reply_to_message_id: Option<i64>,
}

/// Qué pasó con un envío que sí salió.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendReport {
    /// Aviso para el usuario: el mensaje se envió, pero algo secundario falló.
    warning: Option<String>,
}

/// Verdadero si el texto tiene forma de dirección de correo. No es una
/// validación completa: evita los envíos que el servidor rechazaría seguro.
fn looks_like_email(text: &str) -> bool {
    match text.split_once('@') {
        Some((user, domain)) => {
            !user.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !text
                    .contains(|c: char| c.is_whitespace() || c.is_control() || "<>,;".contains(c))
        }
        None => false,
    }
}

/// Ajustes y credenciales al día para conectar con los servidores de una cuenta.
pub async fn connection(
    state: &State<'_, AppState>,
    account_id: &str,
) -> CommandResult<(
    cuelebre_sync::account::AccountSettings,
    cuelebre_sync::imap::Auth,
)> {
    use cuelebre_sync::account::{AccountSettings, Keychain, credentials};
    let account =
        with_store(state, |store| store.account(account_id))?.ok_or("la cuenta ya no existe")?;
    let settings = AccountSettings::from_json(&account.settings).map_err(text)?;
    let client = crate::sync::google_client();
    let auth = credentials(
        &account.id,
        &account.email,
        &settings,
        &Keychain,
        client.as_ref(),
    )
    .await
    .map_err(text)?;
    Ok((settings, auth))
}

/// Envía un mensaje y guarda su copia en «Enviados».
///
/// Si el envío falla no se ha enviado nada y se devuelve el motivo. Si el
/// envío sale pero la copia no se puede guardar, se avisa sin dar error.
#[tauri::command]
pub async fn send_message(state: State<'_, AppState>, draft: Draft) -> CommandResult<SendReport> {
    use cuelebre_sync::imap::ImapSession;
    use cuelebre_sync::smtp::{OutgoingMessage, send};

    let recipients = draft.to.iter().chain(&draft.cc).chain(&draft.bcc);
    if let Some(bad) = recipients
        .clone()
        .find(|address| !looks_like_email(&address.email))
    {
        return Err(format!(
            "«{}» no es una dirección de correo válida",
            bad.email
        ));
    }
    if recipients.count() == 0 {
        return Err("el mensaje no tiene destinatarios".into());
    }

    // Todo lo que sale de la base de datos se lee antes de esperar a la red.
    let (account, reply, sent_folder) = with_store(&state, |store| {
        let account = store.account(&draft.account_id)?;
        let reply = match draft.reply_to_message_id {
            Some(id) => store.reply_context(id)?,
            None => None,
        };
        let sent_folder = store
            .folders(&draft.account_id)?
            .into_iter()
            .find(|folder| folder.role == Some(FolderRole::Sent))
            .map(|folder| folder.path);
        Ok((account, reply, sent_folder))
    })?;
    let account = account.ok_or("la cuenta ya no existe")?;
    // Una respuesta solo puede referirse a un mensaje de la misma cuenta.
    let reply = reply.filter(|context| context.account_id == account.id);

    let (settings, auth) = connection(&state, &account.id).await?;

    let message = OutgoingMessage {
        from: Some(Address {
            name: Some(account.display_name.clone())
                .filter(|name| !name.is_empty() && *name != account.email),
            email: account.email.clone(),
        }),
        to: draft.to,
        cc: draft.cc,
        bcc: draft.bcc,
        subject: draft.subject,
        text: draft.text,
        in_reply_to: reply
            .as_ref()
            .and_then(|context| context.message_id.clone()),
        references: reply.map(|context| context.references).unwrap_or_default(),
        ..OutgoingMessage::default()
    };
    let sent = send(&settings.smtp_config(auth.clone()), &message)
        .await
        .map_err(|error| format!("no se pudo enviar: {error}"))?;

    // Gmail guarda él solo la copia de lo que se envía por su SMTP.
    let mut warning = None;
    if account.provider != "gmail" {
        let saved = match sent_folder {
            Some(folder) => async {
                let mut session = ImapSession::connect(&settings.imap_config(auth)).await?;
                session.append(&folder, &sent.raw, true).await?;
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

#[cfg(test)]
mod tests {
    use super::looks_like_email;

    #[test]
    fn obviously_wrong_addresses_are_refused() {
        assert!(looks_like_email("ana@cuelebre.test"));
        assert!(looks_like_email("ana.perez+x@correo.example.org"));
        for bad in [
            "",
            "ana",
            "@x.test",
            "ana@",
            "ana@local",
            "ana @x.test",
            "ana@x.test, otro@x.test",
            "ana@x.test\r\nBcc: z@x.test",
            "<ana@x.test>",
            "ana@.test",
        ] {
            assert!(!looks_like_email(bad), "{bad:?}");
        }
    }
}
