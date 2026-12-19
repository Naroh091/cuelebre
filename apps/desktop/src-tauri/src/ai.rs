// SPDX-License-Identifier: GPL-3.0-only

//! IA con las claves del usuario, vista desde la aplicación.
//!
//! Aquí se decide qué correo puede salir del equipo antes de que salga: solo
//! el de las cuentas para las que el usuario ha dado permiso, y nunca el de
//! las carpetas y remitentes que ha excluido. También se lleva la cuenta de lo
//! gastado y se respeta el tope del mes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cuelebre_ai::agent::{self as loop_, Step, ToolOutput, ToolRunner};
use cuelebre_ai::assist::{Assistant, InboxItem, Rewrite, RuleAction};
use cuelebre_ai::config::{AiConfig, Endpoint, Kind, ModelRef, Purpose, Secret};
use cuelebre_ai::provider::{AiError, Boxed, ChatRequest, Effort, Message, Model, Usage};
use cuelebre_core::agent::{self, Outcome};
use cuelebre_core::assist::{Reading, Spent, Summary, Triage, UsageRow};
use cuelebre_core::permit::{Client, Level, Scope};
use cuelebre_core::{FolderRole, Store};
use cuelebre_sync::account::{Keychain, SecretStore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{Notify, oneshot};

use crate::AppState;
use crate::commands::{CommandResult, text, with_store};

/// Texto que va llegando, o un paso de una conversación con herramientas.
pub(crate) const EVENT_AI: &str = "cuelebre://ai";
/// El asistente quiere hacer algo y espera el sí del usuario.
const EVENT_CONFIRM: &str = "cuelebre://ai-confirm";
/// Hay hilos recién clasificados.
const EVENT_TRIAGE: &str = "cuelebre://triage";

/// Ajuste donde se guarda la configuración.
const SETTING: &str = "ai";
/// Caracteres de cada mensaje que se envían como mucho.
const MESSAGE_CHARS: usize = 12_000;
/// Hilos que se clasifican de una vez, para no gastar de golpe.
const TRIAGE_BATCH: u32 = 12;
/// No se clasifica correo más viejo que esto.
const TRIAGE_WINDOW: i64 = 3 * 24 * 3600;
/// Vueltas de herramientas en una respuesta del asistente.
const ASK_TURNS: usize = 12;
/// Cuánto se espera a que el usuario confirme algo.
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(300);

/// Una conversación con el asistente.
struct Chat {
    request: ChatRequest,
    accounts: Vec<String>,
}

#[derive(Default)]
pub struct AiState {
    /// Secretos ya leídos del llavero, para no pedirlos cada vez.
    secrets: Mutex<HashMap<String, Secret>>,
    /// Peticiones en marcha, para poder pararlas.
    running: Mutex<HashMap<u32, Arc<Notify>>>,
    chats: Mutex<HashMap<u32, Chat>>,
    confirms: Mutex<HashMap<u64, oneshot::Sender<bool>>>,
    pub(crate) next_confirm: Mutex<u64>,
    /// Cuentas que se están clasificando ahora mismo.
    sorting: Mutex<Vec<String>>,
    /// Cuentas que se están indexando para buscar por significado.
    pub indexing: Mutex<Vec<String>>,
    /// Conversaciones con el constructor de Views, con lo que llevan gastado.
    pub builds: Mutex<HashMap<u32, crate::views::Build>>,
    /// Previsualizaciones que esperan el diagnóstico de la interfaz.
    pub previews: Mutex<HashMap<u64, oneshot::Sender<String>>>,
}

fn keychain_id(endpoint: &str) -> String {
    format!("ai:{endpoint}")
}

pub fn config_of(store: &Store) -> AiConfig {
    store
        .setting(SETTING)
        .ok()
        .flatten()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

pub fn config(state: &AppState) -> CommandResult<AiConfig> {
    with_store(state, |store| Ok(config_of(store)))
}

fn save(state: &AppState, config: &AiConfig) -> CommandResult<()> {
    let value = serde_json::to_value(config).map_err(text)?;
    with_store(state, |store| store.set_setting(SETTING, &value))
}

pub fn secret(state: &AppState, endpoint: &Endpoint) -> CommandResult<Secret> {
    if let Some(found) = state.ai.secrets.lock().map_err(text)?.get(&endpoint.id) {
        return Ok(found.clone());
    }
    let stored = Keychain.get(&keychain_id(&endpoint.id)).map_err(text)?;
    let secret = match stored {
        // Una clave suelta también vale, sin cabeceras.
        Some(stored) => serde_json::from_str(&stored).unwrap_or(Secret {
            key: stored,
            headers: Vec::new(),
        }),
        None => Secret::default(),
    };
    if secret.key.is_empty() && endpoint.kind != Kind::Ollama && secret.headers.is_empty() {
        return Err(format!("Falta la clave de «{}».", endpoint.name));
    }
    state
        .ai
        .secrets
        .lock()
        .map_err(text)?
        .insert(endpoint.id.clone(), secret.clone());
    Ok(secret)
}

/// Falla si ya se ha gastado el tope del mes.
pub fn check_budget(state: &AppState, config: &AiConfig) -> CommandResult<()> {
    if let Some(limit) = config.monthly_limit {
        let spent = with_store(state, |store| store.spent_this_month())?;
        if spent as f64 >= limit * 1_000_000.0 {
            return Err(AiError::Budget.to_string());
        }
    }
    Ok(())
}

/// Un modelo listo para usar, con lo necesario para apuntar su gasto.
pub(crate) struct Service {
    pub(crate) model: Box<dyn Model>,
    pub(crate) endpoint: Endpoint,
    pub(crate) name: String,
    pub(crate) config: AiConfig,
}

impl Service {
    fn assistant(&self) -> Assistant<'_> {
        Assistant {
            model: self.model.as_ref(),
            model_name: &self.name,
            language: "es",
        }
    }
}

pub(crate) fn service(state: &AppState, purpose: Purpose) -> CommandResult<Service> {
    let config = config(state)?;
    let chosen: ModelRef = config
        .model_for(purpose)
        .cloned()
        .ok_or("La IA no está configurada. Añade un servicio en Preferencias › IA.")?;
    let endpoint = config
        .endpoint(&chosen.endpoint)
        .cloned()
        .ok_or("El servicio de IA elegido ya no existe.")?;
    check_budget(state, &config)?;
    let model = cuelebre_ai::connect(&endpoint, secret(state, &endpoint)?).map_err(text)?;
    Ok(Service {
        model,
        endpoint,
        name: chosen.model,
        config,
    })
}

pub(crate) fn record(state: &AppState, service: &Service, feature: &str, usage: Usage) {
    let spent = Spent {
        input: usage.input,
        output: usage.output,
        cached: usage.cached,
        cost_micros: service
            .config
            .cost_micros(&service.endpoint, &service.name, usage),
    };
    let _ = with_store(state, |store| {
        store.record_usage(feature, &service.endpoint.id, &service.name, spent)
    });
}

/// Los mensajes de un hilo que se pueden enviar a la IA, y a nombre de quién.
fn readings(
    store: &Store,
    config: &AiConfig,
    thread_id: i64,
) -> Result<(Vec<Reading>, String, String), String> {
    let account_id = store
        .thread_account(thread_id)
        .map_err(text)?
        .ok_or("Esa conversación ya no existe.")?;
    if !config.allows_account(&account_id) {
        return Err("No has dado permiso para usar la IA con esta cuenta. Puedes hacerlo en Preferencias › IA.".to_owned());
    }
    let account = store
        .account(&account_id)
        .map_err(text)?
        .ok_or("La cuenta ya no existe.")?;
    let folders = store.folders(&account_id).map_err(text)?;
    let excluded_folder = |folder_id: i64| {
        folders
            .iter()
            .find(|folder| folder.id == folder_id)
            .is_none_or(|folder| config.excludes_folder(&folder.path))
    };
    let readings: Vec<Reading> = store
        .thread_reading(thread_id, MESSAGE_CHARS)
        .map_err(text)?
        .into_iter()
        .filter(|reading| !excluded_folder(reading.folder_id))
        .filter(|reading| {
            !reading
                .from
                .iter()
                .any(|from| config.excludes_sender(&from.email))
        })
        .collect();
    if readings.is_empty() {
        return Err("Has excluido este correo de la IA.".to_owned());
    }
    let me = if account.display_name.is_empty() {
        account.email
    } else {
        account.display_name
    };
    Ok((readings, me, account_id))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Delta<'a> {
    pub(crate) token: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) text: Option<&'a str>,
    /// Herramienta que empieza o acaba, en una conversación con el asistente.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tool: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) done: Option<bool>,
}

pub(crate) fn streamer(app: &AppHandle, token: u32) -> impl FnMut(&str) + Send + use<> {
    let app = app.clone();
    move |part: &str| {
        let _ = app.emit(
            EVENT_AI,
            Delta {
                token,
                text: Some(part),
                tool: None,
                label: None,
                done: None,
            },
        );
    }
}

/// Espera a un trabajo, salvo que se pida pararlo con su `token`.
pub(crate) async fn cancellable<T>(
    state: &AppState,
    token: u32,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let stop = Arc::new(Notify::new());
    state
        .ai
        .running
        .lock()
        .map_err(text)?
        .insert(token, stop.clone());
    let result = tokio::select! {
        result = work => result,
        () = stop.notified() => Err(AiError::Cancelled.to_string()),
    };
    if let Ok(mut running) = state.ai.running.lock() {
        running.remove(&token);
    }
    result
}

// ---------------------------------------------------------------------------
// Configuración

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigView {
    #[serde(flatten)]
    config: AiConfig,
    /// Servicios que tienen clave guardada.
    with_key: Vec<String>,
}

#[tauri::command(async)]
pub fn ai_config(state: State<'_, AppState>) -> CommandResult<ConfigView> {
    let config = config(&state)?;
    let with_key = config
        .endpoints
        .iter()
        .filter(|endpoint| {
            Keychain
                .get(&keychain_id(&endpoint.id))
                .is_ok_and(|found| found.is_some())
        })
        .map(|endpoint| endpoint.id.clone())
        .collect();
    Ok(ConfigView { config, with_key })
}

/// Guarda todo menos los servicios, que tienen sus propias órdenes.
#[tauri::command(async)]
pub fn ai_save_options(state: State<'_, AppState>, options: AiConfig) -> CommandResult<()> {
    let current = config(&state)?;
    let known = |chosen: &Option<ModelRef>| {
        chosen
            .as_ref()
            .is_none_or(|chosen| current.endpoint(&chosen.endpoint).is_some())
    };
    if !known(&options.fast) || !known(&options.capable) || !known(&options.embed) {
        return Err("Se ha elegido un servicio que no existe.".to_owned());
    }
    if options
        .monthly_limit
        .is_some_and(|limit| !limit.is_finite() || limit < 0.0)
    {
        return Err("El tope de gasto no es válido.".to_owned());
    }
    let rules = options
        .rules
        .iter()
        .map(|rule| rule.trim().chars().take(300).collect::<String>())
        .filter(|rule| !rule.is_empty())
        .take(20)
        .collect();
    save(
        &state,
        &AiConfig {
            endpoints: current.endpoints,
            rules,
            ..options
        },
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointInput {
    /// Vacío para crear uno nuevo.
    #[serde(default)]
    id: String,
    name: String,
    kind: Kind,
    base_url: String,
    /// `None` conserva la clave que hubiera.
    key: Option<String>,
    /// Cabeceras de más. `None` conserva las que hubiera.
    headers: Option<Vec<(String, String)>>,
    #[serde(default)]
    prices: Vec<cuelebre_ai::config::Price>,
}

/// Crea o cambia un servicio. La clave va al llavero; aquí no se guarda.
#[tauri::command(async)]
pub fn ai_save_endpoint(state: State<'_, AppState>, input: EndpointInput) -> CommandResult<String> {
    let mut config = config(&state)?;
    let name = input.name.trim();
    if name.is_empty() {
        return Err("Ponle un nombre al servicio.".to_owned());
    }
    let existing = config.endpoint(&input.id).cloned();
    let id = match &existing {
        Some(found) => found.id.clone(),
        None => (1u32..)
            .map(|number| format!("ia{number}"))
            .find(|candidate| config.endpoint(candidate).is_none())
            .unwrap_or_default(),
    };
    let previous = match &existing {
        Some(found) => secret(&state, found).unwrap_or_default(),
        None => Secret::default(),
    };
    let headers = match input.headers {
        Some(headers) => headers
            .into_iter()
            .map(|(name, value)| (name.trim().to_owned(), value))
            .filter(|(name, value)| !name.is_empty() && !value.is_empty())
            .collect(),
        None => previous.headers,
    };
    if let Some((bad, _)) = headers.iter().find(|(name, value)| {
        !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            || value.chars().any(char::is_control)
    }) {
        return Err(format!("«{bad}» no vale como cabecera."));
    }
    let new_secret = Secret {
        key: input.key.map_or(previous.key, |key| key.trim().to_owned()),
        headers,
    };
    let endpoint = Endpoint {
        id: id.clone(),
        name: name.to_owned(),
        kind: input.kind,
        base_url: input.base_url.trim().trim_end_matches('/').to_owned(),
        header_names: new_secret
            .headers
            .iter()
            .map(|(name, _)| name.clone())
            .collect(),
        // Si cambia la dirección, lo que se sabía del servicio ya no vale.
        models: existing
            .as_ref()
            .filter(|found| found.base_url == input.base_url.trim().trim_end_matches('/'))
            .map(|found| found.models.clone())
            .unwrap_or_default(),
        capabilities: existing
            .as_ref()
            .filter(|found| found.base_url == input.base_url.trim().trim_end_matches('/'))
            .and_then(|found| found.capabilities),
        prices: input.prices,
    };
    endpoint.check().map_err(text)?;
    Keychain
        .set(
            &keychain_id(&id),
            &serde_json::to_string(&new_secret).map_err(text)?,
        )
        .map_err(text)?;
    state.ai.secrets.lock().map_err(text)?.remove(&id);
    match config.endpoints.iter_mut().find(|found| found.id == id) {
        Some(found) => *found = endpoint,
        None => config.endpoints.push(endpoint),
    }
    save(&state, &config)?;
    Ok(id)
}

#[tauri::command(async)]
pub fn ai_remove_endpoint(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    let mut config = config(&state)?;
    config.endpoints.retain(|endpoint| endpoint.id != id);
    for chosen in [&mut config.fast, &mut config.capable, &mut config.embed] {
        if chosen.as_ref().is_some_and(|chosen| chosen.endpoint == id) {
            *chosen = None;
        }
    }
    Keychain.delete(&keychain_id(&id)).map_err(text)?;
    state.ai.secrets.lock().map_err(text)?.remove(&id);
    save(&state, &config)
}

/// Prueba la conexión con un servicio y apunta lo que sabe hacer.
#[tauri::command]
pub async fn ai_test_endpoint(
    state: State<'_, AppState>,
    id: String,
    model: String,
) -> CommandResult<cuelebre_ai::Probe> {
    let endpoint = config(&state)?
        .endpoint(&id)
        .cloned()
        .ok_or("Ese servicio ya no existe.")?;
    let found = cuelebre_ai::probe(&endpoint, secret(&state, &endpoint)?, model.trim())
        .await
        .map_err(text)?;
    let mut config = config(&state)?;
    if let Some(saved) = config.endpoints.iter_mut().find(|saved| saved.id == id) {
        saved.models.clone_from(&found.models);
        if let Some(mut capabilities) = found.capabilities {
            capabilities.embeddings = saved.capabilities.is_some_and(|known| known.embeddings);
            saved.capabilities = Some(capabilities);
        }
    }
    save(&state, &config)?;
    Ok(found)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageView {
    month_start: i64,
    rows: Vec<UsageRow>,
    /// Lo gastado este mes con precio conocido, en millonésimas de dólar.
    spent_micros: i64,
}

#[tauri::command(async)]
pub fn ai_usage(state: State<'_, AppState>) -> CommandResult<UsageView> {
    with_store(&state, |store| {
        let month_start = store.month_start()?;
        Ok(UsageView {
            month_start,
            rows: store.usage_since(month_start)?,
            spent_micros: store.spent_this_month()?,
        })
    })
}

/// Para una petición en marcha.
#[tauri::command(async)]
pub fn ai_cancel(state: State<'_, AppState>, token: u32) -> CommandResult<()> {
    if let Some(stop) = state.ai.running.lock().map_err(text)?.get(&token) {
        stop.notify_one();
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Resumen

/// El resumen guardado de un hilo, sin pedir nada a nadie.
#[tauri::command(async)]
pub fn ai_summary(state: State<'_, AppState>, thread_id: i64) -> CommandResult<Option<Summary>> {
    with_store(&state, |store| store.summary(thread_id))
}

/// Resume un hilo. Si ya hay un resumen que vale, lo devuelve sin gastar.
#[tauri::command]
pub async fn ai_summarize(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: i64,
    token: u32,
    refresh: bool,
) -> CommandResult<Summary> {
    if !refresh
        && let Some(saved) = with_store(&state, |store| store.summary(thread_id))?
        && saved.current
    {
        return Ok(saved);
    }
    let service = service(&state, Purpose::Capable)?;
    let (readings, me, own, fingerprint) = {
        let store = state.store.lock().map_err(text)?;
        let (readings, me, account_id) = readings(&store, &service.config, thread_id)?;
        let own = store
            .account(&account_id)
            .map_err(text)?
            .map(|account| account.email)
            .unwrap_or_default();
        (
            readings,
            me,
            own,
            store.thread_fingerprint(thread_id).map_err(text)?,
        )
    };
    // Lo que dice cada uno solo se pide donde hablan varios: tres correos o más y al menos
    // dos personas que no son el usuario.
    let others: std::collections::HashSet<String> = readings
        .iter()
        .filter_map(|reading| reading.from.first())
        .map(|from| from.email.to_lowercase())
        .filter(|email| !email.eq_ignore_ascii_case(&own))
        .collect();
    let voices = readings.len() >= 3 && others.len() >= 2;
    let pieces = cancellable(&state, token, async {
        Ok(service
            .assistant()
            .summarize_parts(&readings, &me, &own, voices)
            .await)
    })
    .await?;
    let (summary, parts) = match pieces {
        Ok((parts, usage)) => {
            record(&state, &service, "summary", usage);
            (parts.plain(), Some(parts))
        }
        // El modelo no ha sabido dar las piezas: se le pide el resumen de siempre, en texto.
        Err(AiError::Format(_)) => {
            let mut on_text = streamer(&app, token);
            let (summary, usage) = cancellable(&state, token, async {
                service
                    .assistant()
                    .summarize(&readings, &me, &mut on_text)
                    .await
                    .map_err(text)
            })
            .await?;
            record(&state, &service, "summary", usage);
            (summary, None)
        }
        Err(error) => return Err(text(error)),
    };
    with_store(&state, |store| {
        store.save_summary(
            thread_id,
            &fingerprint,
            &service.name,
            &summary,
            parts.as_ref(),
        )?;
        store.summary(thread_id)
    })?
    .ok_or_else(|| "No se pudo guardar el resumen.".to_owned())
}

/// Cuenta lo que hay en la bandeja de entrada de las cuentas con permiso.
#[tauri::command]
pub async fn ai_digest(
    app: AppHandle,
    state: State<'_, AppState>,
    account_ids: Vec<String>,
    token: u32,
) -> CommandResult<String> {
    let service = service(&state, Purpose::Capable)?;
    let (items, me) = {
        let store = state.store.lock().map_err(text)?;
        let mut items = Vec::new();
        let mut me = String::new();
        for account_id in &account_ids {
            if !service.config.allows_account(account_id) {
                continue;
            }
            let Some(account) = store.account(account_id).map_err(text)? else {
                continue;
            };
            if me.is_empty() {
                me = if account.display_name.is_empty() {
                    account.email
                } else {
                    account.display_name
                };
            }
            let inbox = store
                .folders(account_id)
                .map_err(text)?
                .into_iter()
                .find(|folder| folder.role == Some(FolderRole::Inbox));
            let Some(inbox) = inbox.filter(|inbox| !service.config.excludes_folder(&inbox.path))
            else {
                continue;
            };
            for thread in store
                .threads(account_id, Some(inbox.id), 40, 0)
                .map_err(text)?
            {
                let people = store.thread_participants(thread.id).map_err(text)?;
                if people
                    .iter()
                    .any(|person| service.config.excludes_sender(&person.email))
                {
                    continue;
                }
                items.push(InboxItem {
                    thread_id: thread.id,
                    from: people
                        .first()
                        .map(|person| person.name.clone().unwrap_or_else(|| person.email.clone()))
                        .unwrap_or_default(),
                    subject: thread.subject,
                    snippet: thread.snippet,
                    unread: thread.unread_count > 0,
                });
            }
        }
        (items, me)
    };
    if items.is_empty() {
        return Err("No hay correo en la bandeja que se pueda enviar a la IA. Revisa los permisos por cuenta en Preferencias › IA.".to_owned());
    }
    let mut on_text = streamer(&app, token);
    let (digest, usage) = cancellable(&state, token, async {
        service
            .assistant()
            .digest(&items, &me, &mut on_text)
            .await
            .map_err(text)
    })
    .await?;
    record(&state, &service, "digest", usage);
    Ok(digest)
}

// ---------------------------------------------------------------------------
// Redacción

/// Escribe el cuerpo de un mensaje: una respuesta a `thread_id` o, sin él,
/// uno nuevo. Va al editor; nunca se envía solo.
#[tauri::command]
pub async fn ai_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: String,
    thread_id: Option<i64>,
    instruction: String,
    token: u32,
) -> CommandResult<String> {
    let service = service(&state, Purpose::Capable)?;
    let (thread, me, samples) = {
        let store = state.store.lock().map_err(text)?;
        let account = store
            .account(&account_id)
            .map_err(text)?
            .ok_or("La cuenta ya no existe.")?;
        let me = if account.display_name.is_empty() {
            account.email
        } else {
            account.display_name
        };
        let thread = match thread_id {
            Some(thread_id) => Some(readings(&store, &service.config, thread_id)?.0),
            None => None,
        };
        // El estilo se aprende de lo enviado, solo si la cuenta tiene permiso.
        let samples = if service.config.allows_account(&account_id) {
            store.sent_samples(&account_id, 4, 1_200).map_err(text)?
        } else {
            Vec::new()
        };
        (thread, me, samples)
    };
    let mut on_text = streamer(&app, token);
    let (draft, usage) = cancellable(&state, token, async {
        let assistant = service.assistant();
        match &thread {
            Some(readings) => {
                assistant
                    .draft_reply(readings, &me, &instruction, &samples, &mut on_text)
                    .await
            }
            None => {
                assistant
                    .draft_new(&me, &instruction, &samples, &mut on_text)
                    .await
            }
        }
        .map_err(text)
    })
    .await?;
    record(&state, &service, "draft", usage);
    Ok(draft)
}

/// Reescribe un texto del propio usuario.
#[tauri::command]
pub async fn ai_rewrite(
    app: AppHandle,
    state: State<'_, AppState>,
    content: String,
    how: Rewrite,
    token: u32,
) -> CommandResult<String> {
    if content.trim().is_empty() {
        return Err("No hay texto que cambiar.".to_owned());
    }
    let service = service(&state, Purpose::Capable)?;
    let mut on_text = streamer(&app, token);
    let (rewritten, usage) = cancellable(&state, token, async {
        service
            .assistant()
            .rewrite(&content, &how, &mut on_text)
            .await
            .map_err(text)
    })
    .await?;
    record(&state, &service, "rewrite", usage);
    Ok(rewritten)
}

/// Hasta tres respuestas cortas a un hilo.
#[tauri::command]
pub async fn ai_quick_replies(
    state: State<'_, AppState>,
    thread_id: i64,
) -> CommandResult<Vec<String>> {
    let service = service(&state, Purpose::Fast)?;
    let (readings, me) = {
        let store = state.store.lock().map_err(text)?;
        let (readings, me, _) = readings(&store, &service.config, thread_id)?;
        (readings, me)
    };
    // Bastan los últimos mensajes.
    let recent = &readings[readings.len().saturating_sub(4)..];
    let (replies, usage) = service
        .assistant()
        .quick_replies(recent, &me)
        .await
        .map_err(text)?;
    record(&state, &service, "replies", usage);
    Ok(replies)
}

// ---------------------------------------------------------------------------
// Clasificación

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageView {
    thread_id: i64,
    #[serde(flatten)]
    triage: Triage,
}

#[tauri::command(async)]
pub fn ai_triage(
    state: State<'_, AppState>,
    thread_ids: Vec<i64>,
) -> CommandResult<Vec<TriageView>> {
    with_store(&state, |store| {
        Ok(store
            .triage_of(&thread_ids)?
            .into_iter()
            .map(|(thread_id, triage)| TriageView { thread_id, triage })
            .collect())
    })
}

/// El cliente con el que se ejecutan las normas del usuario, para que quede
/// en el registro como todo lo demás que no hace él a mano.
fn rules_client() -> Client {
    let mut client = Client::assistant(Level::Reversible, Scope::default());
    client.name = "Normas del correo".to_owned();
    client
}

async fn sort_account(app: &AppHandle, account_id: &str) -> Result<usize, String> {
    let state = app.state::<AppState>();
    let service = service(&state, Purpose::Fast)?;
    if !service.config.triage || !service.config.allows_account(account_id) {
        return Ok(0);
    }
    let since = crate::sync::now() - TRIAGE_WINDOW;
    let threads = with_store(&state, |store| {
        store.threads_to_triage(account_id, since, TRIAGE_BATCH)
    })?;
    let mut sorted = 0;
    for thread_id in threads {
        let prepared = {
            let store = state.store.lock().map_err(text)?;
            readings(&store, &service.config, thread_id)
                .ok()
                .map(|(readings, me, _)| {
                    (
                        readings,
                        me,
                        store.thread_fingerprint(thread_id).unwrap_or_default(),
                    )
                })
        };
        // Lo excluido no se clasifica; tampoco se vuelve a intentar cada vez.
        let Some((readings, me, fingerprint)) = prepared else {
            continue;
        };
        let recent = &readings[readings.len().saturating_sub(3)..];
        let (result, usage) = service
            .assistant()
            .sort(recent, &me, &service.config.rules)
            .await
            .map_err(text)?;
        record(&state, &service, "triage", usage);
        with_store(&state, |store| {
            store.save_triage(thread_id, &fingerprint, &result.triage)
        })?;
        sorted += 1;
        if let Some((_, action)) = result.rule {
            let (tool, args) = match action {
                RuleAction::Archive => ("archive", json!({"thread": thread_id})),
                RuleAction::MarkRead => ("mark", json!({"thread": thread_id, "read": true})),
                RuleAction::Flag => ("mark", json!({"thread": thread_id, "flagged": true})),
                RuleAction::None => continue,
            };
            let done = {
                let mut store = state.store.lock().map_err(text)?;
                agent::call(&mut store, &rules_client(), tool, &args)
            };
            if let Ok(Outcome::Done { touched, .. }) = done {
                for account in touched {
                    state.status.wake(&account);
                }
            }
        }
    }
    Ok(sorted)
}

/// Clasifica en segundo plano lo que haya llegado a una cuenta.
pub fn sort_arrivals(app: &AppHandle, account_id: &str) {
    let state = app.state::<AppState>();
    {
        let Ok(mut sorting) = state.ai.sorting.lock() else {
            return;
        };
        if sorting.iter().any(|id| id == account_id) {
            return;
        }
        sorting.push(account_id.to_owned());
    }
    let (app, account_id) = (app.clone(), account_id.to_owned());
    tauri::async_runtime::spawn(async move {
        let sorted = sort_account(&app, &account_id).await;
        let state = app.state::<AppState>();
        if let Ok(mut sorting) = state.ai.sorting.lock() {
            sorting.retain(|id| id != &account_id);
        }
        match sorted {
            Ok(0) => {}
            Ok(_) => {
                let _ = app.emit(EVENT_TRIAGE, &account_id);
            }
            // Sin IA configurada no hay nada que contar.
            Err(error) if error.contains("no está configurada") => {}
            Err(error) => eprintln!("[ia] no se pudo clasificar el correo: {error}"),
        }
    });
}

/// Clasifica ya lo pendiente de una cuenta, a petición del usuario.
#[tauri::command]
pub async fn ai_triage_now(app: AppHandle, account_id: String) -> CommandResult<usize> {
    let sorted = sort_account(&app, &account_id).await?;
    if sorted > 0 {
        let _ = app.emit(EVENT_TRIAGE, &account_id);
    }
    Ok(sorted)
}

// ---------------------------------------------------------------------------
// Preguntar al buzón

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Confirm {
    id: u64,
    token: u32,
    tool: String,
    /// Qué va a hacer, dicho para el usuario.
    summary: String,
    detail: String,
}

/// Lo que el asistente puede ver: las cuentas con permiso, sin lo excluido.
fn assistant_client(store: &Store, config: &AiConfig, accounts: &[String]) -> Client {
    let allowed: Vec<String> = accounts
        .iter()
        .filter(|id| config.allows_account(id))
        .cloned()
        .collect();
    let mut denied_folders = Vec::new();
    for account in &allowed {
        for folder in store.folders(account).unwrap_or_default() {
            if config.excludes_folder(&folder.path) {
                denied_folders.push(folder.id);
            }
        }
    }
    Client::assistant(
        Level::Drafts,
        Scope {
            accounts: Some(allowed),
            folders: None,
            denied_folders,
            denied_senders: config.excluded_senders.clone(),
        },
    )
}

/// El correo que la IA puede leer según las preferencias: solo las cuentas
/// con permiso, sin las carpetas ni los remitentes apartados.
/// Añade a un fallo la sospecha de que el modelo no usa herramientas.
///
/// La prueba de conexión es una sola petición, con un modelo concreto, y
/// puede equivocarse: no impide intentarlo, solo explica un fallo.
pub(crate) fn tools_hint(service: &Service, error: String) -> String {
    if service.endpoint.capabilities().tools || error == AiError::Cancelled.to_string() {
        return error;
    }
    format!(
        "{error} En la prueba de conexión, este servicio no usó herramientas: puede que «{}» no sepa. Si es así, elige otro modelo en Preferencias › IA.",
        service.name
    )
}

pub(crate) fn ai_scope(store: &Store, config: &AiConfig) -> Scope {
    let all: Vec<String> = store
        .accounts()
        .unwrap_or_default()
        .into_iter()
        .map(|account| account.id)
        .collect();
    assistant_client(store, config, &all).scope
}

/// Lo que ha costado un uso, en millonésimas de dólar.
pub(crate) fn cost_micros(service: &Service, usage: Usage) -> Option<u64> {
    service
        .config
        .cost_micros(&service.endpoint, &service.name, usage)
        .map(|micros| micros.max(0) as u64)
}

/// Dice con palabras lo que va a hacer una herramienta que cambia algo.
fn describe(tool: &str, input: &Value) -> (String, String) {
    match tool {
        "create_draft" => {
            let to = input["to"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            let subject = input["subject"].as_str().unwrap_or_default();
            (
                if to.is_empty() {
                    "Dejar un borrador de respuesta".to_owned()
                } else {
                    format!("Dejar un borrador para {to}")
                },
                format!(
                    "{}{}",
                    if subject.is_empty() {
                        String::new()
                    } else {
                        format!("{subject}\n\n")
                    },
                    input["text"].as_str().unwrap_or_default()
                ),
            )
        }
        other => (format!("Usar {other}"), input.to_string()),
    }
}

struct MailboxRunner {
    app: AppHandle,
    client: Client,
    token: u32,
}

impl MailboxRunner {
    /// Pregunta al usuario y espera su respuesta.
    async fn confirmed(&self, tool: &str, input: &Value) -> bool {
        let state = self.app.state::<AppState>();
        let (sender, receiver) = oneshot::channel();
        let id = {
            let (Ok(mut next), Ok(mut confirms)) =
                (state.ai.next_confirm.lock(), state.ai.confirms.lock())
            else {
                return false;
            };
            *next += 1;
            confirms.insert(*next, sender);
            *next
        };
        let (summary, detail) = describe(tool, input);
        let _ = self.app.emit(
            EVENT_CONFIRM,
            Confirm {
                id,
                token: self.token,
                tool: tool.to_owned(),
                summary,
                detail,
            },
        );
        let answer = tokio::time::timeout(CONFIRM_TIMEOUT, receiver).await;
        if let Ok(mut confirms) = state.ai.confirms.lock() {
            confirms.remove(&id);
        }
        matches!(answer, Ok(Ok(true)))
    }
}

impl ToolRunner for MailboxRunner {
    fn run<'a>(&'a mut self, name: &'a str, input: &'a Value) -> Boxed<'a, ToolOutput> {
        Box::pin(async move {
            let changes = agent::catalogue()
                .iter()
                .any(|tool| tool.name == name && tool.level > Level::Read);
            if changes && !self.confirmed(name, input).await {
                let state = self.app.state::<AppState>();
                let _ = with_store(&state, |store| {
                    store.audit(
                        &self.client,
                        name,
                        "el usuario no lo ha aceptado",
                        "rejected",
                    )
                });
                return ToolOutput::error("El usuario no ha aceptado esta acción. No la repitas.");
            }
            let state = self.app.state::<AppState>();
            let outcome = match state.store.lock() {
                Ok(mut store) => agent::call(&mut store, &self.client, name, input),
                Err(error) => return ToolOutput::error(error.to_string()),
            };
            match outcome {
                Ok(Outcome::Done { value, touched }) => {
                    for account in touched {
                        state.status.wake(&account);
                    }
                    ToolOutput::ok(value.to_string())
                }
                Ok(Outcome::Pending { summary, .. }) => ToolOutput::ok(format!(
                    "Pendiente de que el usuario lo confirme en la aplicación: {summary}"
                )),
                Ok(Outcome::Attachment { message_id, index }) => {
                    match crate::attachments::as_text(&self.app, &state, message_id, index).await {
                        Ok(content) => ToolOutput::ok(content),
                        Err(error) => ToolOutput::error(error),
                    }
                }
                Err(error) => ToolOutput::error(error.to_string()),
            }
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    text: String,
    /// Verdadero si se cortó antes de terminar.
    cut: bool,
}

/// Hace una pregunta al asistente dentro de la conversación `chat`.
#[tauri::command]
pub async fn ai_ask(
    app: AppHandle,
    state: State<'_, AppState>,
    chat: u32,
    question: String,
    account_ids: Vec<String>,
    token: u32,
) -> CommandResult<Answer> {
    let question = question.trim();
    if question.is_empty() {
        return Err("Escribe una pregunta.".to_owned());
    }
    let service = service(&state, Purpose::Capable)?;
    let (client, me, today) = {
        let store = state.store.lock().map_err(text)?;
        let client = assistant_client(&store, &service.config, &account_ids);
        let first = client
            .scope
            .accounts
            .as_ref()
            .and_then(|accounts| accounts.first())
            .ok_or("No has dado permiso para usar la IA con ninguna de estas cuentas. Puedes hacerlo en Preferencias › IA.")?;
        let account = store
            .account(first)
            .map_err(text)?
            .ok_or("La cuenta ya no existe.")?;
        let me = if account.display_name.is_empty() {
            account.email
        } else {
            account.display_name
        };
        let today = store.today().map_err(text)?;
        (
            client,
            me,
            format!("{:04}-{:02}-{:02}", today.year, today.month, today.day),
        )
    };
    // Se retoma la conversación si sigue siendo sobre las mismas cuentas.
    let mut request = {
        let mut chats = state.ai.chats.lock().map_err(text)?;
        match chats.remove(&chat) {
            Some(previous) if previous.accounts == account_ids => previous.request,
            _ => ChatRequest {
                messages: Vec::new(),
                max_tokens: 8_000,
                effort: Effort::Medium,
                ..ChatRequest::default()
            },
        }
    };
    request.model.clone_from(&service.name);
    request.system = loop_::mailbox_system(&me, &today, "español", true);
    request.tools = loop_::specs(&agent::available(&client));
    let before = request.messages.len();
    request.messages.push(Message::user(question));

    let mut runner = MailboxRunner {
        app: app.clone(),
        client,
        token,
    };
    let emitter = app.clone();
    let mut on_step = move |step: Step<'_>| {
        let delta = match step {
            Step::Text(part) => Delta {
                token,
                text: Some(part),
                tool: None,
                label: None,
                done: None,
            },
            Step::ToolStart { name, input } => Delta {
                token,
                text: None,
                tool: Some(name),
                label: Some(match name {
                    "search" => {
                        format!("Buscando «{}»", input["query"].as_str().unwrap_or_default())
                    }
                    "read_thread" => "Leyendo una conversación".to_owned(),
                    "list_threads" => "Mirando lo más reciente".to_owned(),
                    "read_attachment" => "Leyendo un adjunto".to_owned(),
                    "create_draft" => "Preparando un borrador".to_owned(),
                    _ => "Consultando el correo".to_owned(),
                }),
                done: Some(false),
            },
            Step::ToolEnd { name, .. } => Delta {
                token,
                text: None,
                tool: Some(name),
                label: None,
                done: Some(true),
            },
        };
        let _ = emitter.emit(EVENT_AI, delta);
    };
    let finished = cancellable(&state, token, async {
        loop_::converse(
            service.model.as_ref(),
            &mut request,
            &mut runner,
            &mut on_step,
            ASK_TURNS,
        )
        .await
        .map_err(text)
    })
    .await;
    let finished = match finished {
        Ok(finished) => finished,
        Err(error) => {
            let error = tools_hint(&service, error);
            // La conversación vuelve a como estaba antes de esta pregunta.
            request.messages.truncate(before);
            state.ai.chats.lock().map_err(text)?.insert(
                chat,
                Chat {
                    request,
                    accounts: account_ids,
                },
            );
            return Err(error);
        }
    };
    record(&state, &service, "ask", finished.usage);
    let answer = Answer {
        text: loop_::clean_answer(&finished.text, &request),
        cut: finished.cut,
    };
    state.ai.chats.lock().map_err(text)?.insert(
        chat,
        Chat {
            request,
            accounts: account_ids,
        },
    );
    Ok(answer)
}

/// Olvida una conversación con el asistente.
#[tauri::command(async)]
pub fn ai_forget_chat(state: State<'_, AppState>, chat: u32) -> CommandResult<()> {
    state.ai.chats.lock().map_err(text)?.remove(&chat);
    Ok(())
}

/// Respuesta del usuario a algo que el asistente quiere hacer.
#[tauri::command(async)]
pub fn ai_confirm(state: State<'_, AppState>, id: u64, allow: bool) -> CommandResult<()> {
    if let Some(waiting) = state.ai.confirms.lock().map_err(text)?.remove(&id) {
        let _ = waiting.send(allow);
    }
    Ok(())
}
