// SPDX-License-Identifier: GPL-3.0-only

//! La aplicación como anfitrión de los agentes de fuera.
//!
//! Abre el socket local por el que la línea de órdenes y el servidor MCP
//! piden herramientas (ADR 0002), y lleva lo que el usuario decide en
//! Preferencias › Agentes: quién tiene acceso, hasta dónde, qué ha hecho y
//! qué espera su visto bueno.

use std::sync::Arc;

use cuelebre_core::agent::{self, Approved, Outcome};
use cuelebre_core::permit::{Approval, AuditEntry, Client, ClientKind, Level, Scope};
use cuelebre_host::{Backend, Boxed, Failure, Reply};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::AppState;
use crate::commands::{CommandResult, text, with_store};

/// Hay una petición nueva esperando al usuario, o una menos.
const EVENT_APPROVALS: &str = "cuelebre://approvals";
/// Días que se guarda el registro de lo que hacen los agentes.
const AUDIT_DAYS: i64 = 90;

struct AppBackend(AppHandle);

impl Backend for AppBackend {
    fn authenticate(&self, token: &str) -> Option<Client> {
        let state = self.0.state::<AppState>();
        let store = state.store.lock().ok()?;
        store.client_by_token(token).ok().flatten()
    }

    fn call<'a>(
        &'a self,
        client: &'a Client,
        name: &'a str,
        args: &'a Value,
    ) -> Boxed<'a, Result<Reply, Failure>> {
        Box::pin(async move {
            let state = self.0.state::<AppState>();
            let outcome = {
                let mut store = state
                    .store
                    .lock()
                    .map_err(|_| Failure::new("internal", "la base de datos no responde"))?;
                agent::call(&mut store, client, name, args)?
            };
            match outcome {
                Outcome::Done { value, touched } => {
                    for account in &touched {
                        state.status.wake(account);
                        crate::sync::announce(&self.0, account);
                    }
                    Ok(Reply::Done(value))
                }
                Outcome::Pending { approval, summary } => {
                    let _ = self.0.emit(EVENT_APPROVALS, ());
                    crate::notify::approval(&self.0, &client.name, &summary);
                    Ok(Reply::Pending { approval, summary })
                }
                Outcome::Attachment { message_id, index } => {
                    crate::attachments::as_text(&self.0, &state, message_id, index)
                        .await
                        .map(|content| Reply::Done(Value::String(content)))
                        .map_err(|error| Failure::new("unavailable", error))
                }
            }
        })
    }
}

/// Abre el socket junto a la base de datos y atiende mientras la aplicación
/// esté abierta. Si ya lo atiende `cuelebre daemon`, se queda él.
pub fn start(app: &AppHandle) {
    let state = app.state::<AppState>();
    let path = cuelebre_host::socket_beside(&state.db_path);
    let _ = with_store(&state, |store| {
        store.prune_audit(crate::sync::now() - AUDIT_DAYS * 24 * 3600)
    });
    let backend = Arc::new(AppBackend(app.clone()));
    tauri::async_runtime::spawn(async move {
        if let Err(error) = cuelebre_host::serve(&path, backend).await {
            eprintln!("agentes: {error}");
        }
    });
}

/// Hace lo que el usuario acaba de aprobar.
fn carry_out(app: &AppHandle, approved: Approved) -> CommandResult<()> {
    let state = app.state::<AppState>();
    match approved {
        Approved::Queued(accounts) => {
            for account in accounts {
                state.status.wake(&account);
                crate::sync::announce(app, &account);
            }
            Ok(())
        }
        Approved::Send { draft_id } => crate::outbox::send_draft(app.clone(), state, draft_id, 0),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Created {
    client: Client,
    /// La clave, que solo se enseña esta vez.
    token: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInfo {
    /// Dónde está el socket, para configurar un agente.
    socket: String,
    /// Falso donde todavía no hay socket local.
    supported: bool,
}

#[tauri::command(async)]
pub fn agents_info(state: State<'_, AppState>) -> HostInfo {
    HostInfo {
        socket: cuelebre_host::socket_beside(&state.db_path)
            .to_string_lossy()
            .into_owned(),
        supported: cfg!(unix),
    }
}

/// Agentes dados de alta y sin revocar.
#[tauri::command]
pub async fn agents_list(state: State<'_, AppState>) -> CommandResult<Vec<Client>> {
    Ok(with_store(&state, |store| store.clients())?
        .into_iter()
        .filter(|client| client.kind == ClientKind::Agent && !client.revoked)
        .collect())
}

#[tauri::command(async)]
pub fn agent_create(
    state: State<'_, AppState>,
    name: String,
    level: Level,
    scope: Scope,
) -> CommandResult<Created> {
    let name = name.trim();
    if name.is_empty() {
        return Err("ponle un nombre para reconocerlo en el registro".into());
    }
    let (client, token) = with_store(&state, |store| {
        store.create_client(name, ClientKind::Agent, level, &scope)
    })?;
    Ok(Created { client, token })
}

#[tauri::command(async)]
pub fn agent_update(
    state: State<'_, AppState>,
    id: i64,
    level: Level,
    scope: Scope,
) -> CommandResult<()> {
    with_store(&state, |store| store.update_client(id, level, &scope))?;
    Ok(())
}

/// Quita el acceso a un agente: su clave deja de valer y lo que tenía
/// pendiente se rechaza.
#[tauri::command(async)]
pub fn agent_revoke(app: AppHandle, state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    with_store(&state, |store| store.revoke_client(id))?;
    let _ = app.emit(EVENT_APPROVALS, ());
    Ok(())
}

#[tauri::command]
pub async fn agents_audit(
    state: State<'_, AppState>,
    client_id: Option<i64>,
    limit: u32,
) -> CommandResult<Vec<AuditEntry>> {
    with_store(&state, |store| store.audit_log(client_id, limit.min(500)))
}

#[tauri::command]
pub async fn approvals_pending(state: State<'_, AppState>) -> CommandResult<Vec<Approval>> {
    with_store(&state, |store| store.pending_approvals())
}

/// Aprueba o rechaza lo que un agente ha pedido.
#[tauri::command(async)]
pub fn approval_resolve(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    approve: bool,
) -> CommandResult<()> {
    let approved = {
        let mut store = state.store.lock().map_err(text)?;
        match store.resolve_approval(id, approve).map_err(text)? {
            Some(approval) if approve => Some(agent::perform(&mut store, &approval).map_err(text)?),
            _ => None,
        }
    };
    let _ = app.emit(EVENT_APPROVALS, ());
    match approved {
        Some(approved) => carry_out(&app, approved),
        None => Ok(()),
    }
}
