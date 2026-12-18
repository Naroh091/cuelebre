// SPDX-License-Identifier: GPL-3.0-only

//! Avisos del sistema cuando llega correo.

use std::time::Duration;

use cuelebre_core::{Arrival, Mark, TaskKind};
use notify_rust::{Notification, NotificationResponse, Timeout};
use tauri::{AppHandle, Manager};

use crate::AppState;
use crate::commands::with_store;
use crate::system::{self, Request};

/// Con más mensajes que estos a la vez, se avisa de todos juntos.
const MAX_AT_ONCE: usize = 3;
/// Cuánto se espera a que se pulse un aviso. Después solo se puede descartar.
const PATIENCE: Duration = Duration::from_secs(12 * 3600);

const ARCHIVE: &str = "archive";
const READ: &str = "read";

/// Qué se enseña en un aviso.
#[derive(Debug, PartialEq, Eq)]
struct Text {
    title: String,
    subtitle: String,
    body: String,
}

fn sender(arrival: &Arrival) -> String {
    arrival
        .from
        .first()
        .map(|from| {
            from.name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| from.email.clone())
        })
        .unwrap_or_else(|| "Remitente desconocido".to_owned())
}

fn one(arrival: &Arrival, show_content: bool) -> Text {
    if !show_content {
        return Text {
            title: "Mensaje nuevo".into(),
            subtitle: String::new(),
            body: format!("En {}", arrival.account_id),
        };
    }
    let subject = arrival.subject.trim();
    Text {
        title: sender(arrival),
        subtitle: if subject.is_empty() {
            "(sin asunto)".into()
        } else {
            subject.to_owned()
        },
        body: arrival.snippet.clone(),
    }
}

fn many(account_id: &str, arrivals: &[Arrival], show_content: bool) -> Text {
    let mut names: Vec<String> = Vec::new();
    for arrival in arrivals {
        let name = sender(arrival);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let more = names.len().saturating_sub(3);
    names.truncate(3);
    let mut body = names.join(", ");
    if more > 0 {
        body.push_str(&format!(" y {more} más"));
    }
    Text {
        title: format!("{} mensajes nuevos", arrivals.len()),
        subtitle: account_id.to_owned(),
        body: if show_content { body } else { String::new() },
    }
}

/// Avisa del correo que acaba de llegar, según lo que diga el usuario en las
/// preferencias. No molesta si ya está mirando la ventana.
pub fn arrived(app: &AppHandle, account_id: &str, arrivals: Vec<Arrival>) {
    if arrivals.is_empty() || system::is_watching(app) {
        return;
    }
    let state = app.state::<AppState>();
    let enabled = |key: &str| system::flag(&state, key, true);
    if !enabled("notifications") {
        return;
    }
    let (sound, show_content) = (enabled("notificationSound"), enabled("notificationContent"));
    if arrivals.len() > MAX_AT_ONCE {
        let text = many(account_id, &arrivals, show_content);
        show(app, text, sound, None);
    } else {
        for arrival in arrivals {
            show(app, one(&arrival, show_content), sound, Some(arrival));
        }
    }
}

/// Avisa de que un agente espera el visto bueno del usuario. Como los demás
/// avisos, solo si no está mirando la ventana y los tiene activados.
pub fn approval(app: &AppHandle, client: &str, summary: &str) {
    let state = app.state::<AppState>();
    if system::is_watching(app) || !system::flag(&state, "notifications", true) {
        return;
    }
    let text = Text {
        title: format!("{client} espera tu confirmación"),
        subtitle: String::new(),
        body: summary.to_owned(),
    };
    show(
        app,
        text,
        system::flag(&state, "notificationSound", true),
        None,
    );
}

/// Enseña un aviso y espera en su propio hilo a lo que se haga con él.
fn show(app: &AppHandle, text: Text, sound: bool, arrival: Option<Arrival>) {
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("aviso".into())
        .spawn(move || {
            let mut notification = Notification::new();
            notification.appname("Cuelebre").summary(&text.title);
            // Solo macOS tiene subtítulo; en el resto va delante del texto.
            if cfg!(target_os = "macos") {
                notification.subtitle(&text.subtitle).body(&text.body);
                notification.timeout(Timeout::Milliseconds(PATIENCE.as_millis() as u32));
            } else {
                notification.body(format!("{}\n{}", text.subtitle, text.body).trim());
                notification.action("default", "Abrir");
            }
            if sound {
                // En macOS, el nombre vacío es el sonido del sistema.
                notification.sound_name(if cfg!(target_os = "macos") {
                    ""
                } else if cfg!(windows) {
                    "Mail"
                } else {
                    "message-new-email"
                });
            }
            if arrival.is_some() {
                notification
                    .action(ARCHIVE, "Archivar")
                    .action(READ, "Marcar como leído");
            }
            let shown = match notification.show() {
                Ok(shown) => shown,
                Err(error) => {
                    // En macOS, sin empaquetar (`tauri dev`) no hay avisos.
                    eprintln!("[avisos] {error}");
                    return;
                }
            };
            let _ = shown.wait_for_response(|response: &NotificationResponse| {
                respond(&app, response, arrival.as_ref());
            });
        });
    if let Err(error) = spawned {
        eprintln!("[avisos] {error}");
    }
}

fn respond(app: &AppHandle, response: &NotificationResponse, arrival: Option<&Arrival>) {
    let done = match (response, arrival) {
        (NotificationResponse::Default, Some(arrival)) => {
            system::ask(
                app,
                Request::Thread {
                    account_id: arrival.account_id.clone(),
                    folder_id: arrival.folder_id,
                    thread_id: arrival.thread_id,
                },
            );
            Ok(())
        }
        (NotificationResponse::Default, None) => {
            system::show_window(app);
            Ok(())
        }
        (NotificationResponse::Action(action), Some(arrival)) => act(app, action, arrival),
        _ => Ok(()),
    };
    if let Err(error) = done {
        eprintln!("[avisos] {error}");
    }
}

/// Archiva o marca como leído desde el propio aviso.
fn act(app: &AppHandle, action: &str, arrival: &Arrival) -> Result<(), String> {
    let state = app.state::<AppState>();
    with_store(&state, |store| {
        let seen = TaskKind::SetMark {
            folder_id: arrival.folder_id,
            uids: vec![arrival.uid],
            mark: Mark::Seen,
            value: true,
        };
        match action {
            READ => {
                store.enqueue_task(&arrival.account_id, &seen)?;
            }
            ARCHIVE => {
                if let Some(destination_id) = store.archive_folder(&arrival.account_id)? {
                    store.enqueue_task(&arrival.account_id, &seen)?;
                    store.enqueue_task(
                        &arrival.account_id,
                        &TaskKind::Move {
                            folder_id: arrival.folder_id,
                            uids: vec![arrival.uid],
                            destination_id,
                        },
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    state.status.wake(&arrival.account_id);
    crate::sync::announce(app, &arrival.account_id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuelebre_core::Address;

    fn arrival(name: &str, subject: &str) -> Arrival {
        Arrival {
            account_id: "ana@cuelebre.test".into(),
            folder_id: 1,
            thread_id: 2,
            uid: 3,
            from: vec![Address {
                name: Some(name.into()),
                email: "x@cuelebre.test".into(),
            }],
            subject: subject.into(),
            snippet: "Hola".into(),
        }
    }

    #[test]
    fn content_is_only_shown_if_wanted() {
        let shown = one(&arrival("Bea", " "), true);
        assert_eq!((&*shown.title, &*shown.subtitle), ("Bea", "(sin asunto)"));
        let hidden = one(&arrival("Bea", "Secreto"), false);
        assert!(!format!("{hidden:?}").contains("Bea"));
        assert!(!format!("{hidden:?}").contains("Secreto"));
    }

    #[test]
    fn many_messages_are_summed_up() {
        let all: Vec<_> = ["Bea", "Carlos", "Bea", "Diana", "Eva"]
            .map(|name| arrival(name, "x"))
            .into();
        let text = many("ana@cuelebre.test", &all, true);
        assert_eq!(text.title, "5 mensajes nuevos");
        assert_eq!(text.body, "Bea, Carlos, Diana y 1 más");
        assert_eq!(many("ana@cuelebre.test", &all, false).body, "");
    }
}
