// SPDX-License-Identifier: GPL-3.0-only

//! Búsqueda por significado: indexado en segundo plano y consulta.
//!
//! Los vectores los calcula el servicio que el usuario haya elegido, que
//! puede estar en este equipo. Solo se indexan las cuentas que él marca, y
//! nunca los remitentes ni las carpetas que ha excluido de la IA.

use std::time::Duration;

use cuelebre_ai::config::{AiConfig, Endpoint};
use cuelebre_ai::provider::Embedder;
use cuelebre_core::assist::Spent;
use cuelebre_core::query;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::AppState;
use crate::ai;
use crate::commands::{CommandResult, ThreadView, found_views, text, with_store};

/// Cambia cuánto hay indexado de una cuenta.
const EVENT_INDEX: &str = "cuelebre://index";
/// Mensajes que se envían juntos a calcular.
const BATCH: u32 = 12;
/// Descanso entre tandas, para no acaparar la red ni la batería.
const PAUSE: Duration = Duration::from_millis(250);
/// Lo que se espera al vector de una consulta antes de buscar solo por palabras.
const QUERY_TIMEOUT: Duration = Duration::from_secs(4);

struct Meaning {
    embedder: Box<dyn Embedder>,
    endpoint: Endpoint,
    model: String,
    config: AiConfig,
}

/// El modelo de vectores elegido, si lo hay.
fn meaning(state: &AppState) -> CommandResult<Option<Meaning>> {
    let config = ai::config(state)?;
    let Some(chosen) = config.embed.clone() else {
        return Ok(None);
    };
    let Some(endpoint) = config.endpoint(&chosen.endpoint).cloned() else {
        return Ok(None);
    };
    let secret = ai::secret(state, &endpoint)?;
    let embedder = cuelebre_ai::connect_embedder(&endpoint, secret, &chosen.model).map_err(text)?;
    Ok(Some(Meaning {
        embedder,
        endpoint,
        model: chosen.model,
        config,
    }))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    account_id: String,
    done: u64,
    total: u64,
    running: bool,
    error: Option<String>,
}

fn status(
    state: &AppState,
    account_id: &str,
    model: &str,
    error: Option<String>,
) -> CommandResult<IndexStatus> {
    let progress = with_store(state, |store| store.passages_progress(account_id, model))?;
    let running = state
        .ai
        .indexing
        .lock()
        .map_err(text)?
        .iter()
        .any(|id| id == account_id);
    Ok(IndexStatus {
        account_id: account_id.to_owned(),
        done: progress.done,
        total: progress.total,
        running: running && error.is_none() && progress.done < progress.total,
        error,
    })
}

/// Indexa lo pendiente de una cuenta, tanda a tanda, hasta acabar.
async fn index_account(app: &AppHandle, account_id: &str) -> CommandResult<()> {
    let state = app.state::<AppState>();
    let mut pruned = false;
    loop {
        // Se vuelve a leer en cada tanda: el usuario puede cambiar de idea a mitad.
        let Some(meaning) = meaning(&state)? else {
            return Ok(());
        };
        if !meaning
            .config
            .indexed_accounts
            .iter()
            .any(|id| id == account_id)
        {
            return Ok(());
        }
        ai::check_budget(&state, &meaning.config)?;
        let model = meaning.embedder.id();
        if !pruned {
            with_store(&state, |store| store.prune_passages(account_id, &model))?;
            pruned = true;
        }
        let pending = with_store(&state, |store| {
            store.passages_pending(account_id, &model, BATCH)
        })?;
        if pending.is_empty() {
            let _ = app.emit(EVENT_INDEX, status(&state, account_id, &model, None)?);
            return Ok(());
        }
        // Lo excluido se apunta como visto, sin enviarlo a ningún sitio.
        let mut texts: Vec<String> = Vec::new();
        let mut spans: Vec<(String, usize)> = Vec::new();
        for message in &pending {
            let excluded = meaning.config.excludes_folder(&message.folder_path)
                || message
                    .from
                    .iter()
                    .any(|from| meaning.config.excludes_sender(from));
            let passages = if excluded {
                Vec::new()
            } else {
                with_store(&state, |store| store.passages_of(message.message_pk))?
            };
            spans.push((message.stable_id.clone(), passages.len()));
            texts.extend(passages);
        }
        let vectors = if texts.is_empty() {
            Vec::new()
        } else {
            meaning.embedder.embed(&texts).await.map_err(text)?
        };
        if vectors.len() != texts.len() {
            return Err("El servicio no ha devuelto un vector por cada texto.".to_owned());
        }
        let chars: usize = texts.iter().map(|text| text.chars().count()).sum();
        let mut pairs = texts.into_iter().zip(vectors);
        {
            let mut store = state.store.lock().map_err(text)?;
            for (stable_id, count) in spans {
                let passages: Vec<(String, Vec<f32>)> = pairs.by_ref().take(count).collect();
                store
                    .save_passages(account_id, &stable_id, &model, &passages)
                    .map_err(text)?;
            }
        }
        if chars > 0 {
            // Los servicios de vectores no siempre dicen cuánto han contado:
            // se estima a cuatro caracteres por token.
            let usage = cuelebre_ai::provider::Usage {
                input: (chars / 4) as u64,
                ..Default::default()
            };
            let spent = Spent {
                input: usage.input,
                output: 0,
                cached: 0,
                cost_micros: meaning
                    .config
                    .cost_micros(&meaning.endpoint, &meaning.model, usage),
            };
            let _ = with_store(&state, |store| {
                store.record_usage("embed", &meaning.endpoint.id, &meaning.model, spent)
            });
        }
        let _ = app.emit(EVENT_INDEX, status(&state, account_id, &model, None)?);
        tokio::time::sleep(PAUSE).await;
    }
}

/// Pone a indexar una cuenta en segundo plano, si no lo está ya.
pub fn start(app: &AppHandle, account_id: &str) {
    let state = app.state::<AppState>();
    {
        let Ok(mut indexing) = state.ai.indexing.lock() else {
            return;
        };
        if indexing.iter().any(|id| id == account_id) {
            return;
        }
        indexing.push(account_id.to_owned());
    }
    let (app, account_id) = (app.clone(), account_id.to_owned());
    tauri::async_runtime::spawn(async move {
        let result = index_account(&app, &account_id).await;
        let state = app.state::<AppState>();
        if let Ok(mut indexing) = state.ai.indexing.lock() {
            indexing.retain(|id| id != &account_id);
        }
        if let Err(error) = result {
            let model = meaning(&state)
                .ok()
                .flatten()
                .map(|meaning| meaning.embedder.id())
                .unwrap_or_default();
            if let Ok(status) = status(&state, &account_id, &model, Some(error)) {
                let _ = app.emit(EVENT_INDEX, status);
            }
        }
    });
}

/// Pone al día el índice de todas las cuentas marcadas.
pub fn start_all(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Ok(config) = ai::config(&state) else {
        return;
    };
    if config.embed.is_none() {
        return;
    }
    for account_id in &config.indexed_accounts {
        start(app, account_id);
    }
}

/// Cuánto hay indexado de cada cuenta marcada.
#[tauri::command(async)]
pub fn ai_index_status(state: State<'_, AppState>) -> CommandResult<Vec<IndexStatus>> {
    let Some(meaning) = meaning(&state)? else {
        return Ok(Vec::new());
    };
    let model = meaning.embedder.id();
    meaning
        .config
        .indexed_accounts
        .iter()
        .map(|account_id| status(&state, account_id, &model, None))
        .collect()
}

/// Empieza o retoma el indexado, y olvida lo que se dejó fuera por si han
/// cambiado las exclusiones.
#[tauri::command(async)]
pub fn ai_index_now(app: AppHandle, state: State<'_, AppState>) -> CommandResult<()> {
    let config = ai::config(&state)?;
    for account_id in &config.indexed_accounts {
        with_store(&state, |store| store.forget_skipped_passages(account_id))?;
    }
    // Lo de las cuentas que ya no se indexan se borra.
    let accounts = with_store(&state, |store| store.accounts())?;
    for account in accounts {
        if config.embed.is_none() || !config.indexed_accounts.contains(&account.id) {
            with_store(&state, |store| store.forget_passages(&account.id))?;
        }
    }
    start_all(&app);
    Ok(())
}

/// Comprueba que un modelo calcula vectores y dice de qué tamaño.
#[tauri::command]
pub async fn ai_test_embeddings(
    state: State<'_, AppState>,
    endpoint: String,
    model: String,
) -> CommandResult<usize> {
    let found = ai::config(&state)?
        .endpoint(&endpoint)
        .cloned()
        .ok_or("Ese servicio ya no existe.")?;
    let secret = ai::secret(&state, &found)?;
    let size = cuelebre_ai::probe_embeddings(&found, secret, model.trim())
        .await
        .map_err(text)?;
    if size == 0 {
        return Err("El servicio ha respondido, pero sin vector.".to_owned());
    }
    Ok(size)
}

/// Busca por palabras y, si la cuenta está indexada, también por significado.
/// Si el vector de la consulta no llega a tiempo, busca solo por palabras.
#[tauri::command]
pub async fn search_hybrid(
    state: State<'_, AppState>,
    account_id: String,
    query: String,
    limit: u32,
) -> CommandResult<Vec<ThreadView>> {
    let limit = limit.min(200);
    let mut vector: Option<(String, Vec<f32>)> = None;
    if let Ok(Some(meaning)) = meaning(&state)
        && meaning.config.indexed_accounts.contains(&account_id)
    {
        let words = with_store(&state, |store| {
            Ok(query::parse(&query, store.today()?)?.map(|expr| query::free_text(&expr)))
        })?
        .unwrap_or_default();
        if words.chars().filter(|c| c.is_alphanumeric()).count() >= 3 {
            let asked = [words];
            let found = tokio::time::timeout(QUERY_TIMEOUT, meaning.embedder.embed(&asked)).await;
            if let Ok(Ok(mut vectors)) = found
                && let Some(first) = vectors.pop()
            {
                vector = Some((meaning.embedder.id(), first));
            }
        }
    }
    with_store(&state, |store| {
        let meaning = vector
            .as_ref()
            .map(|(model, vector)| (model.as_str(), vector.as_slice()));
        let found = store.hybrid_search(&account_id, &query, limit, meaning)?;
        found_views(store, &account_id, found)
    })
}
