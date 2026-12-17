// SPDX-License-Identifier: GPL-3.0-only

//! Búsqueda en los servidores, además de en lo guardado.

use cuelebre_core::Store;
use cuelebre_core::query::{self, Expr};
use cuelebre_sync::imap::ImapSession;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::AppState;
use crate::commands::{CommandResult, connection, text, with_store};

/// El servidor ha traído resultados o ha terminado de buscar.
const EVENT_FOUND: &str = "cuelebre://found";

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    /// La búsqueda a la que responde, para descartar las de consultas viejas.
    token: u32,
    account_id: String,
    /// Mensajes nuevos guardados desde el aviso anterior.
    added: usize,
    done: bool,
    error: Option<String>,
}

/// Busca en el servidor de cada cuenta y guarda lo que falte. Deja de atender
/// la búsqueda anterior. No espera: avisa con `cuelebre://found`.
#[tauri::command(async)]
pub fn search_server(
    app: AppHandle,
    state: State<'_, AppState>,
    account_ids: Vec<String>,
    query: String,
    token: u32,
) -> CommandResult<()> {
    let mut running = state.searches.lock().map_err(text)?;
    for search in running.drain(..) {
        search.abort();
    }
    let today = with_store(&state, |store| store.today())?;
    let Some(expr) = query::parse(&query, today).map_err(text)? else {
        return Ok(());
    };
    for account_id in account_ids {
        let (app, expr) = (app.clone(), expr.clone());
        running.push(tauri::async_runtime::spawn(async move {
            let tell = |added: usize, done: bool, error: Option<String>| {
                let _ = app.emit(
                    EVENT_FOUND,
                    Found {
                        token,
                        account_id: account_id.clone(),
                        added,
                        done,
                        error,
                    },
                );
            };
            let partial = |added: usize| tell(added, false, None);
            let result = in_account(&app, &account_id, &expr, &partial).await;
            tell(0, true, result.err());
        }));
    }
    Ok(())
}

/// Deja de buscar en los servidores.
#[tauri::command(async)]
pub fn cancel_search(state: State<'_, AppState>) -> CommandResult<()> {
    for search in state.searches.lock().map_err(text)?.drain(..) {
        search.abort();
    }
    Ok(())
}

async fn in_account(
    app: &AppHandle,
    account_id: &str,
    expr: &Expr,
    tell: &impl Fn(usize),
) -> CommandResult<()> {
    let state = app.state::<AppState>();
    let (settings, auth) = connection(&state, account_id).await?;
    let mut session = ImapSession::connect(&settings.imap_config(auth))
        .await
        .map_err(text)?;
    let mut store = Store::open(&state.db_path).map_err(text)?;
    let found = cuelebre_sync::search::search_server(
        &mut session,
        &mut store,
        account_id,
        expr,
        &mut |added| tell(added),
    )
    .await;
    let _ = session.logout().await;
    found.map(|_| ()).map_err(text)
}
