// SPDX-License-Identifier: GPL-3.0-only

//! Sincronización en segundo plano: un hilo por cuenta.
//!
//! Cada hilo tiene su propia conexión a la base de datos y avisa a la interfaz
//! con eventos cuando llega algo o cambia el estado de la conexión.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cuelebre_core::{Account, Store};
use cuelebre_sync::account::{AccountSettings, AuthMethod, Keychain, credentials};
use cuelebre_sync::imap::ImapError;
use cuelebre_sync::oauth::OAuthClient;
use cuelebre_sync::sync::{
    DEFAULT_POLL_INTERVAL, SyncError, SyncProgress, WatchEvent, watch_account_woken,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;

const EVENT_SYNCED: &str = "cuelebre://synced";
const EVENT_STATUS: &str = "cuelebre://sync-status";
/// Espera antes de reintentar tras un error que no es de conexión.
const RETRY_AFTER_ERROR: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncState {
    Syncing,
    Idle,
    Offline,
    Error,
}

/// Estado de la sincronización de una cuenta, tal como lo ve la interfaz.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub account_id: String,
    pub state: SyncState,
    pub message: Option<String>,
    /// Última pasada completa (segundos Unix).
    pub last_sync: Option<i64>,
    /// Por dónde va la pasada en curso, si está trayendo mensajes. Cada aviso
    /// con progreso significa que hay datos nuevos que mostrar.
    pub progress: Option<Progress>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// Ruta de la carpeta que se está descargando.
    folder: Option<String>,
    folder_number: usize,
    folder_count: usize,
    folder_done: usize,
    folder_total: usize,
    /// Mensajes guardados en toda la pasada.
    added: usize,
}

impl From<SyncProgress> for Progress {
    fn from(progress: SyncProgress) -> Self {
        Self {
            folder: progress.folder,
            folder_number: progress.folder_number,
            folder_count: progress.folder_count,
            folder_done: progress.folder_done,
            folder_total: progress.folder_total,
            added: progress.added,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Synced {
    account_id: String,
    added: usize,
    removed: usize,
    flags_updated: usize,
}

/// Estado de todas las cuentas, compartido entre los hilos y las órdenes.
#[derive(Clone, Default)]
pub struct StatusBoard {
    statuses: Arc<Mutex<HashMap<String, SyncStatus>>>,
    /// Un aviso por cuenta para que no espere a su siguiente repaso.
    wakers: Arc<Mutex<HashMap<String, Arc<Notify>>>>,
}

impl StatusBoard {
    /// Pide a una cuenta que sincronice ya, por ejemplo porque hay una tarea
    /// nueva que enviar al servidor.
    pub fn wake(&self, account_id: &str) {
        if let Ok(wakers) = self.wakers.lock()
            && let Some(waker) = wakers.get(account_id)
        {
            waker.notify_one();
        }
    }

    fn waker(&self, account_id: &str) -> Arc<Notify> {
        self.wakers
            .lock()
            .map(|mut wakers| wakers.entry(account_id.to_owned()).or_default().clone())
            .unwrap_or_default()
    }

    pub fn all(&self) -> Vec<SyncStatus> {
        let mut all: Vec<SyncStatus> = self
            .statuses
            .lock()
            .map(|board| board.values().cloned().collect())
            .unwrap_or_default();
        all.sort_by(|a, b| a.account_id.cmp(&b.account_id));
        all
    }

    /// Olvida una cuenta que se ha quitado.
    pub fn forget(&self, account_id: &str) {
        if let Ok(mut board) = self.statuses.lock() {
            board.remove(account_id);
        }
        if let Ok(mut wakers) = self.wakers.lock() {
            wakers.remove(account_id);
        }
    }

    fn set(&self, app: &AppHandle, account_id: &str, state: SyncState, message: Option<String>) {
        self.publish(app, account_id, state, message, None);
    }

    fn publish(
        &self,
        app: &AppHandle,
        account_id: &str,
        state: SyncState,
        message: Option<String>,
        progress: Option<Progress>,
    ) {
        let Ok(mut board) = self.statuses.lock() else {
            return;
        };
        let previous = board.get(account_id).and_then(|status| status.last_sync);
        let status = SyncStatus {
            account_id: account_id.to_owned(),
            state,
            message,
            last_sync: if state == SyncState::Idle {
                Some(now())
            } else {
                previous
            },
            progress,
        };
        board.insert(account_id.to_owned(), status.clone());
        drop(board);
        let _ = app.emit(EVENT_STATUS, status);
    }
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

/// Avisa de los mensajes que han llegado desde la última vez. Tras la primera
/// descarga de una cuenta solo apunta por dónde va.
fn tell_arrivals(app: &AppHandle, db_path: &PathBuf, account_id: &str, last: &mut Option<i64>) {
    let found = Store::open(db_path).and_then(|store| {
        let arrivals = match *last {
            Some(after) => store.arrivals(account_id, after)?,
            None => Vec::new(),
        };
        Ok((arrivals, store.last_message(account_id)?))
    });
    if let Ok((arrivals, now)) = found {
        *last = now;
        crate::notify::arrived(app, account_id, arrivals);
    }
}

/// Dice a la interfaz que ha cambiado algo de una cuenta sin que ella lo pidiera.
pub fn announce(app: &AppHandle, account_id: &str) {
    let _ = app.emit(
        EVENT_SYNCED,
        Synced {
            account_id: account_id.to_owned(),
            added: 0,
            removed: 0,
            flags_updated: 1,
        },
    );
}

/// Datos de la aplicación OAuth de Google: los de las variables de entorno al
/// ejecutar o, si no, los que hubiera al compilar. Así una copia instalada
/// puede iniciar sesión y en el repositorio no hay nada.
pub fn google_client() -> Option<OAuthClient> {
    let pick = |name: &str, built_in: Option<&str>| {
        std::env::var(name)
            .ok()
            .or_else(|| built_in.map(str::to_owned))
            .filter(|value| !value.is_empty())
    };
    Some(OAuthClient {
        client_id: pick(
            "CUELEBRE_GOOGLE_CLIENT_ID",
            option_env!("CUELEBRE_GOOGLE_CLIENT_ID"),
        )?,
        client_secret: pick(
            "CUELEBRE_GOOGLE_CLIENT_SECRET",
            option_env!("CUELEBRE_GOOGLE_CLIENT_SECRET"),
        ),
    })
}

/// Arranca la sincronización de una cuenta en su propio hilo.
pub fn spawn(app: AppHandle, db_path: PathBuf, account: Account, board: StatusBoard) {
    let account_id = account.id.clone();
    let name = format!("sync-{account_id}");
    let spawned = std::thread::Builder::new().name(name).spawn({
        let (app, board, account_id) = (app.clone(), board.clone(), account_id.clone());
        move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    board.set(&app, &account_id, SyncState::Error, Some(error.to_string()));
                    return;
                }
            };
            runtime.block_on(keep_synced(&app, &db_path, &account, &board));
        }
    });
    if let Err(error) = spawned {
        board.set(&app, &account_id, SyncState::Error, Some(error.to_string()));
    }
}

/// Mantiene una cuenta al día mientras la aplicación esté abierta.
async fn keep_synced(app: &AppHandle, db_path: &PathBuf, account: &Account, board: &StatusBoard) {
    // Una cuenta sin ajustes de conexión solo tiene correo guardado.
    if account.settings == "{}" {
        return;
    }
    // De lo que ya estaba guardado no se avisa; de lo que llegue después, sí.
    let mut last_known = Store::open(db_path)
        .and_then(|store| store.last_message(&account.id))
        .ok()
        .flatten();
    loop {
        board.set(app, &account.id, SyncState::Syncing, None);
        let error = match sync_once(app, db_path, account, board, &mut last_known).await {
            Ok(()) => continue,
            Err(error) => error,
        };
        // Si la cuenta se ha quitado mientras tanto, este hilo ya no hace falta.
        let still_there = Store::open(db_path)
            .and_then(|store| store.account(&account.id))
            .is_ok_and(|found| found.is_some());
        if !still_there {
            board.forget(&account.id);
            return;
        }
        board.set(app, &account.id, SyncState::Error, Some(error));
        tokio::time::sleep(RETRY_AFTER_ERROR).await;
    }
}

/// Conecta y vigila la cuenta hasta que haga falta renovar las credenciales
/// (`Ok`) o haya un error que explicar al usuario (`Err`).
async fn sync_once(
    app: &AppHandle,
    db_path: &PathBuf,
    account: &Account,
    board: &StatusBoard,
    last_known: &mut Option<i64>,
) -> Result<(), String> {
    let settings = AccountSettings::from_json(&account.settings).map_err(|e| e.to_string())?;
    let uses_oauth = matches!(settings.auth, AuthMethod::OAuth { .. });
    let client = if uses_oauth {
        Some(google_client().ok_or(
            "Faltan los datos de la aplicación de Google (CUELEBRE_GOOGLE_CLIENT_ID). \
             Consulta docs/gmail-oauth.md.",
        )?)
    } else {
        None
    };
    let auth = credentials(
        &account.id,
        &account.email,
        &settings,
        &Keychain,
        client.as_ref(),
    )
    .await
    .map_err(|error| error.to_string())?;
    let config = settings.imap_config(auth);
    let mut store = Store::open(db_path).map_err(|error| error.to_string())?;
    let connected = Instant::now();

    let waker = board.waker(&account.id);
    let result = watch_account_woken(
        &config,
        &mut store,
        &account.id,
        DEFAULT_POLL_INTERVAL,
        settings.sync_options(),
        &waker,
        |event| match event {
            WatchEvent::Progress(progress) => {
                board.publish(
                    app,
                    &account.id,
                    SyncState::Syncing,
                    None,
                    Some(progress.into()),
                );
            }
            WatchEvent::Synced(report) => {
                let sum = |pick: fn(&cuelebre_sync::sync::FolderReport) -> usize| {
                    report.folders.iter().map(pick).sum::<usize>()
                };
                let synced = Synced {
                    account_id: account.id.clone(),
                    added: sum(|folder| folder.added),
                    removed: sum(|folder| folder.removed),
                    flags_updated: sum(|folder| folder.flags_updated),
                };
                board.set(app, &account.id, SyncState::Idle, None);
                let added = synced.added > 0;
                let _ = app.emit(EVENT_SYNCED, synced);
                if added {
                    tell_arrivals(app, db_path, &account.id, last_known);
                    crate::ai::sort_arrivals(app, &account.id);
                    crate::index::start(app, &account.id);
                }
            }
            WatchEvent::Disconnected { error, .. } => {
                board.set(app, &account.id, SyncState::Offline, Some(error));
            }
        },
    )
    .await;
    match result {
        // Un rechazo con un testigo que llevaba un rato en uso: ha caducado.
        Err(SyncError::Imap(ImapError::Auth(_)))
            if uses_oauth && connected.elapsed() > Duration::from_secs(60) =>
        {
            Ok(())
        }
        Err(error) => Err(error.to_string()),
        Ok(never) => match never {},
    }
}
