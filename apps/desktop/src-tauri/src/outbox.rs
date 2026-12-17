// SPDX-License-Identifier: GPL-3.0-only

//! Bandeja de salida: los mensajes esperan aquí unos segundos para poder
//! deshacer el envío.
//!
//! Mientras espera, un mensaje sigue siendo un borrador abierto de este equipo.
//! Si el programa se cierra de golpe no se envía a destiempo: al volver a
//! abrirlo está en «Borradores».

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cuelebre_core::{Address, FolderRole};
use cuelebre_sync::imap::ImapSession;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Notify;

use crate::AppState;
use crate::commands::{CommandResult, connection, text, with_store};

const EVENT_SENT: &str = "cuelebre://sent";
/// Espera más larga que se admite.
const MAX_DELAY: u64 = 60;
/// Lo que se espera a que salga el correo pendiente al cerrar el programa.
const QUIT_PATIENCE: Duration = Duration::from_secs(45);

/// Mensajes en espera y en camino.
#[derive(Clone, Default)]
pub struct Outbox {
    /// Los que aún se pueden deshacer, con un aviso para que no esperen más.
    waiting: Arc<Mutex<HashMap<i64, Arc<Notify>>>>,
    sending: Arc<AtomicUsize>,
}

impl Outbox {
    /// Saca un mensaje de la espera. Falso si ya no estaba.
    fn take(&self, draft_id: i64) -> bool {
        self.waiting
            .lock()
            .is_ok_and(|mut waiting| waiting.remove(&draft_id).is_some())
    }

    /// Como [`Self::take`], pero solo si es la misma espera: un mensaje puede
    /// haberse deshecho y vuelto a enviar mientras tanto.
    fn claim(&self, draft_id: i64, hurry: &Arc<Notify>) -> bool {
        self.waiting.lock().is_ok_and(|mut waiting| {
            let same = waiting
                .get(&draft_id)
                .is_some_and(|current| Arc::ptr_eq(current, hurry));
            same && waiting.remove(&draft_id).is_some()
        })
    }

    pub fn is_empty(&self) -> bool {
        self.sending.load(Ordering::SeqCst) == 0
            && self.waiting.lock().is_ok_and(|waiting| waiting.is_empty())
    }

    fn hurry(&self) {
        if let Ok(waiting) = self.waiting.lock() {
            waiting.values().for_each(|notify| notify.notify_one());
        }
    }
}

/// Cómo acabó un envío.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Sent {
    draft_id: i64,
    account_id: String,
    /// Por qué no se ha enviado. El mensaje sigue en «Borradores».
    error: Option<String>,
    /// El mensaje se envió, pero algo secundario falló.
    warning: Option<String>,
}

/// Pone un borrador a la espera de enviarse. Rechaza enseguida lo que no se
/// podría enviar; el resultado del envío llega con un evento.
#[tauri::command(async)]
pub fn send_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    draft_id: i64,
    delay: u64,
) -> CommandResult<()> {
    let draft = with_store(&state, |store| store.reopen_draft(draft_id))?
        .ok_or("ese borrador ya no existe")?;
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
    let account_id = draft.account_id;
    let hurry = Arc::new(Notify::new());
    {
        let mut waiting = state.outbox.waiting.lock().map_err(text)?;
        if waiting.contains_key(&draft_id) {
            return Ok(());
        }
        waiting.insert(draft_id, hurry.clone());
    }
    let outbox = state.outbox.clone();
    tauri::async_runtime::spawn(async move {
        let wait = Duration::from_secs(delay.min(MAX_DELAY));
        let _ = tokio::time::timeout(wait, hurry.notified()).await;
        // Se cuenta como «en camino» antes de dejar de esperar, para que al
        // cerrar el programa no parezca que no queda nada.
        outbox.sending.fetch_add(1, Ordering::SeqCst);
        if outbox.claim(draft_id, &hurry) {
            let state = app.state::<AppState>();
            let (error, warning) = match deliver(&state, draft_id).await {
                Ok(warning) => (None, warning),
                Err(error) => {
                    let _ = with_store(&state, |store| store.close_draft(draft_id));
                    (Some(error), None)
                }
            };
            state.status.wake(&account_id);
            let _ = app.emit(
                EVENT_SENT,
                Sent {
                    draft_id,
                    account_id,
                    error,
                    warning,
                },
            );
        }
        outbox.sending.fetch_sub(1, Ordering::SeqCst);
    });
    Ok(())
}

/// Deshace un envío en espera. Falso si ya ha salido.
#[tauri::command(async)]
pub fn cancel_send(state: State<'_, AppState>, draft_id: i64) -> bool {
    state.outbox.take(draft_id)
}

/// Envía un borrador, guarda su copia en «Enviados» y lo quita de borradores.
///
/// Si devuelve un error no se ha enviado nada y el borrador sigue guardado. Si
/// el envío sale pero la copia no se puede guardar, devuelve un aviso.
async fn deliver(state: &State<'_, AppState>, draft_id: i64) -> CommandResult<Option<String>> {
    // Todo lo que sale de la base de datos se lee antes de esperar a la red.
    let (draft, files) = with_store(state, |store| {
        Ok((
            store.draft(draft_id)?,
            store.draft_attachment_contents(draft_id)?,
        ))
    })?;
    let draft = draft
        .filter(|draft| !draft.closed)
        .ok_or("ese borrador ya no existe")?;
    let (account, sent_folder) = with_store(state, |store| {
        let sent_folder = store
            .folders(&draft.account_id)?
            .into_iter()
            .find(|folder| folder.role == Some(FolderRole::Sent))
            .map(|folder| folder.path);
        Ok((store.account(&draft.account_id)?, sent_folder))
    })?;
    let account = account.ok_or("la cuenta ya no existe")?;

    let (settings, auth) = connection(state, &account.id).await?;
    let message = cuelebre_sync::drafts::outgoing(&account, draft, files);
    let sent = cuelebre_sync::smtp::send(&settings.smtp_config(auth.clone()), &message)
        .await
        .map_err(text)?;

    let mut warning = None;
    if let Err(error) = with_store(state, |store| store.discard_draft(draft_id)) {
        warning = Some(format!("Sigue en «Borradores»: {error}"));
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
                "No se pudo guardar la copia en «Enviados»: {error}"
            ));
        }
    }
    Ok(warning)
}

/// Cierra el programa cuando haya salido el correo que está esperando.
pub fn quit(app: &AppHandle) {
    let outbox = app.state::<AppState>().outbox.clone();
    if outbox.is_empty() {
        app.exit(0);
        return;
    }
    for window in app.webview_windows().into_values() {
        let _ = window.hide();
    }
    outbox.hurry();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = tokio::time::timeout(QUIT_PATIENCE, async {
            while !outbox.is_empty() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await;
        app.exit(0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_message_is_taken_only_once() {
        let outbox = Outbox::default();
        assert!(outbox.is_empty());
        outbox.waiting.lock().unwrap().insert(7, Arc::default());
        assert!(!outbox.is_empty());
        assert!(outbox.take(7));
        assert!(!outbox.take(7));
        assert!(outbox.is_empty());

        // Deshecho y vuelto a enviar: la primera espera ya no manda.
        let (first, second) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        outbox.waiting.lock().unwrap().insert(7, second.clone());
        assert!(!outbox.claim(7, &first));
        assert!(outbox.claim(7, &second));
    }
}
