// SPDX-License-Identifier: GPL-3.0-only

//! Órdenes que la interfaz puede invocar.
//!
//! Todas devuelven sus errores como texto en español, listo para mostrar.

use std::time::Duration;

use cuelebre_core::store::{Folder, MessageDetail, ThreadSummary};
use cuelebre_core::{Address, FolderRole, Mark, MessageFlags, Store, TaskKind};
use serde::Serialize;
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
    /// Firma en HTML; vacía si no hay.
    signature: String,
}

impl From<cuelebre_core::Account> for AccountView {
    fn from(account: cuelebre_core::Account) -> Self {
        Self {
            id: account.id,
            email: account.email,
            display_name: account.display_name,
            provider: account.provider,
            signature: account.signature,
        }
    }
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
    /// En una búsqueda, el asunto y un trozo del texto con lo encontrado
    /// entre los caracteres 2 y 3.
    #[serde(skip_serializing_if = "Option::is_none")]
    marked_subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    excerpt: Option<String>,
    /// Si se ha encontrado por lo que dice, el pasaje que más se parece.
    #[serde(skip_serializing_if = "Option::is_none")]
    meaning: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentView {
    /// Posición de la parte dentro del mensaje, para pedir su contenido.
    index: u32,
    filename: Option<String>,
    content_type: String,
    size: u64,
    /// Verdadero si se enseña dentro del texto.
    inline: bool,
    /// Nombre (`cid:`) con el que el texto se refiere a él.
    content_id: Option<String>,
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
    /// Borrador de este equipo del que el mensaje es una copia, si lo hay.
    draft_id: Option<i64>,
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
    let own = store.account(account_id)?.map(|account| account.email);
    threads
        .into_iter()
        .map(|thread| {
            // De lo que solo ha escrito el usuario interesa a quién va.
            let mut participants = store.thread_participants(thread.id)?;
            let is_own = |address: &Address| {
                own.as_ref()
                    .is_some_and(|own| own.eq_ignore_ascii_case(&address.email))
            };
            if participants.iter().all(is_own) {
                participants.extend(store.thread_recipients(thread.id)?);
            }
            Ok(ThreadView {
                participants,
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
                marked_subject: None,
                excerpt: None,
                meaning: None,
            })
        })
        .collect()
}

fn message_view(
    store: &Store,
    detail: MessageDetail,
) -> Result<MessageView, cuelebre_core::StoreError> {
    Ok(MessageView {
        draft_id: store.draft_of_message(detail.summary.id)?,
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
                inline: crate::attachments::is_shown_in(
                    detail.html.as_deref(),
                    attachment.content_id.as_deref(),
                ),
                content_id: attachment.content_id,
            })
            .collect(),
        text: detail.text,
        html: detail.html,
    })
}

#[tauri::command(async)]
pub fn list_accounts(state: State<'_, AppState>) -> CommandResult<Vec<AccountView>> {
    with_store(&state, |store| {
        Ok(store.accounts()?.into_iter().map(Into::into).collect())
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
        store
            .thread_details(thread_id, folder_id)?
            .into_iter()
            .map(|detail| message_view(store, detail))
            .collect()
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
        let found = store.search_threads(&account_id, &query, limit.min(200))?;
        found_views(store, &account_id, found)
    })
}

/// Lo encontrado en una búsqueda, listo para la lista de conversaciones.
pub fn found_views(
    store: &Store,
    account_id: &str,
    found: Vec<cuelebre_core::store::Found>,
) -> Result<Vec<ThreadView>, cuelebre_core::StoreError> {
    let (threads, marks): (Vec<_>, Vec<_>) = found
        .into_iter()
        .map(|found| (found.thread, (found.subject, found.excerpt, found.meaning)))
        .unzip();
    let mut views = thread_views(store, account_id, threads)?;
    for (view, (subject, excerpt, meaning)) in views.iter_mut().zip(marks) {
        view.marked_subject = subject;
        view.excerpt = excerpt;
        view.meaning = meaning;
    }
    Ok(views)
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
        let previous = store.account(&email)?;
        let already_there = previous.is_some();
        // Volver a iniciar sesión no borra el nombre que se haya puesto.
        let name = previous.map(|account| account.display_name);
        store.upsert_account(&email, &email, &name.unwrap_or_default())?;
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
    Ok(account.into())
}

/// Cambia el nombre del remitente y la firma de una cuenta.
#[tauri::command(async)]
pub fn set_account_identity(
    state: State<'_, AppState>,
    account_id: String,
    display_name: String,
    signature: String,
) -> CommandResult<()> {
    with_store(&state, |store| {
        store.set_account_identity(&account_id, display_name.trim(), &signature)
    })?;
    Ok(())
}

/// Ajustes que se han cambiado alguna vez. La interfaz pone los de serie.
#[tauri::command(async)]
pub fn list_settings(
    state: State<'_, AppState>,
) -> CommandResult<serde_json::Map<String, serde_json::Value>> {
    with_store(&state, |store| Ok(store.settings()?.into_iter().collect()))
}

#[tauri::command(async)]
pub fn set_setting(
    state: State<'_, AppState>,
    key: String,
    value: serde_json::Value,
) -> CommandResult<()> {
    with_store(&state, |store| store.set_setting(&key, &value))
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
