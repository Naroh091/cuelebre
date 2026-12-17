// SPDX-License-Identifier: GPL-3.0-only

//! Encaje con el sistema: icono junto al reloj, contador de no leídos, segundo
//! plano, arranque con el equipo y enlaces `mailto:`.

use cuelebre_core::Address;
use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Emitter, Manager, State, Url, WebviewWindow};
use tauri_plugin_autostart::ManagerExt;

use crate::AppState;
use crate::commands::{CommandResult, text, with_store};

/// Hay algo que la interfaz debe atender (`take_requests`).
const EVENT_REQUEST: &str = "cuelebre://request";
/// Argumento con el que arranca el sistema: sin enseñar la ventana.
pub const HIDDEN: &str = "--oculto";
const TRAY: &str = "principal";

/// Algo que se pide desde fuera de la ventana. Se guarda hasta que la interfaz
/// lo recoge, porque puede llegar antes de que esté lista.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Request {
    Compose {
        to: Vec<Address>,
        cc: Vec<Address>,
        bcc: Vec<Address>,
        subject: String,
        text: String,
    },
    Thread {
        account_id: String,
        folder_id: i64,
        thread_id: i64,
    },
}

/// Un ajuste de sí o no, con su valor de serie.
pub fn flag(state: &AppState, key: &str, default: bool) -> bool {
    with_store(state, |store| store.setting(key))
        .ok()
        .flatten()
        .and_then(|value| value.as_bool())
        .unwrap_or(default)
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

pub fn show_window(app: &AppHandle) {
    if let Some(window) = window(app) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Verdadero si la ventana está delante.
pub fn is_watching(app: &AppHandle) -> bool {
    window(app).is_some_and(|window| {
        window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
    })
}

/// Verdadero si cerrar la ventana debe dejar el programa en marcha.
pub fn stays_open(app: &AppHandle) -> bool {
    flag(
        &app.state::<AppState>(),
        "background",
        cfg!(target_os = "macos"),
    )
}

/// Trae la ventana al frente y le pide algo.
pub fn ask(app: &AppHandle, request: Request) {
    if let Ok(mut requests) = app.state::<AppState>().requests.lock() {
        requests.push(request);
    }
    show_window(app);
    let _ = app.emit(EVENT_REQUEST, ());
}

/// Lo que se haya pedido desde fuera y siga sin atender.
#[tauri::command(async)]
pub fn take_requests(state: State<'_, AppState>) -> CommandResult<Vec<Request>> {
    Ok(std::mem::take(&mut *state.requests.lock().map_err(text)?))
}

/// Atiende un enlace `mailto:`. Falso si no lo es.
pub fn open_mailto(app: &AppHandle, url: &Url) -> bool {
    let Some(request) = parse_mailto(url) else {
        return false;
    };
    ask(app, request);
    true
}

/// Lee un enlace `mailto:` (RFC 6068). Solo se admiten los campos que el
/// usuario va a ver antes de enviar; nunca adjuntos ni otras cabeceras.
pub fn parse_mailto(url: &Url) -> Option<Request> {
    if url.scheme() != "mailto" {
        return None;
    }
    let mut to = addresses(url.path());
    let (mut cc, mut bcc) = (Vec::new(), Vec::new());
    let (mut subject, mut body) = (String::new(), String::new());
    for pair in url.query().unwrap_or_default().split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        match name.to_ascii_lowercase().as_str() {
            "to" => to.extend(addresses(value)),
            "cc" => cc.extend(addresses(value)),
            "bcc" => bcc.extend(addresses(value)),
            "subject" => subject = decode(value).replace(['\r', '\n'], " "),
            "body" => body = decode(value).replace("\r\n", "\n"),
            _ => {}
        }
    }
    Some(Request::Compose {
        to,
        cc,
        bcc,
        subject,
        text: body,
    })
}

fn addresses(list: &str) -> Vec<Address> {
    list.split(',')
        .map(|address| decode(address).trim().to_owned())
        .filter(|address| !address.is_empty())
        .map(|email| Address { name: None, email })
        .collect()
}

/// Descodifica `%XX`. Al contrario que en un formulario, `+` es un signo más.
fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Pone el icono junto al reloj.
pub fn build_tray(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "tray-show", "Abrir Cuelebre", true, None::<&str>)?,
            &MenuItem::with_id(app, "tray-new", "Redactar", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "tray-quit", "Salir de Cuelebre", true, None::<&str>)?,
        ],
    )?;
    let tray = TrayIconBuilder::with_id(TRAY);
    // En macOS el sistema lo pinta del color de la barra; en el resto va en color.
    let tray = if cfg!(target_os = "macos") {
        tray.icon_templated(tauri::include_image!("icons/tray.png"))
    } else {
        tray.icon(tauri::include_image!("icons/32x32.png"))
    };
    tray.tooltip("Cuelebre")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "tray-show" => show_window(app),
            "tray-new" => ask(
                app,
                Request::Compose {
                    to: Vec::new(),
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    subject: String::new(),
                    text: String::new(),
                },
            ),
            "tray-quit" => crate::outbox::quit(app),
            _ => {}
        })
        .build(app)
}

/// Enseña cuántos mensajes hay sin leer en el dock y junto al icono.
#[tauri::command]
pub fn set_unread(app: AppHandle, count: u32) -> CommandResult<()> {
    let shown = (count > 0).then_some(count);
    if let Some(window) = window(&app) {
        // Windows no tiene contador en la barra de tareas.
        let _ = window.set_badge_count(shown.map(i64::from));
    }
    if let Some(tray) = app.tray_by_id(TRAY) {
        let label = match shown {
            Some(1) => "Cuelebre: 1 sin leer".to_owned(),
            Some(n) => format!("Cuelebre: {n} sin leer"),
            None => "Cuelebre".to_owned(),
        };
        tray.set_tooltip(Some(label)).map_err(text)?;
    }
    Ok(())
}

/// Lo que depende del sistema y no de los ajustes guardados.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemState {
    autostart: bool,
    /// Falso si se ejecuta sin instalar: el sistema no puede arrancarlo, avisar
    /// en su nombre ni darle los enlaces de correo.
    installed: bool,
}

/// En macOS, la ruta del `.app` desde el que se ejecuta.
fn bundle() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .map(std::path::Path::to_owned)
}

fn installed() -> bool {
    if cfg!(target_os = "macos") {
        bundle().is_some()
    } else {
        !cfg!(debug_assertions)
    }
}

#[tauri::command(async)]
pub fn system_state(app: AppHandle) -> SystemState {
    SystemState {
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        installed: installed(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SystemChange {
    Autostart(bool),
    /// Pide ser el programa de correo del sistema.
    DefaultMail,
}

#[tauri::command(async)]
pub fn change_system(app: AppHandle, change: SystemChange) -> CommandResult<()> {
    if !installed() {
        return Err("hace falta instalar Cuelebre para cambiar esto".into());
    }
    match change {
        SystemChange::Autostart(true) => app.autolaunch().enable().map_err(text),
        SystemChange::Autostart(false) => app.autolaunch().disable().map_err(text),
        SystemChange::DefaultMail => become_default_mail(&app),
    }
}

/// macOS pregunta al usuario antes de cambiarlo.
#[cfg(target_os = "macos")]
fn become_default_mail(_app: &AppHandle) -> CommandResult<()> {
    const SCRIPT: &str = "function run(argv) {
        ObjC.import('AppKit');
        const done = $.NSWorkspace.sharedWorkspace;
        done.setDefaultApplicationAtURLToOpenURLsWithSchemeCompletionHandler(
            $.NSURL.fileURLWithPath(argv[0]), 'mailto', undefined);
        delay(1);
    }";
    let bundle = bundle().ok_or("hace falta instalar Cuelebre para cambiar esto")?;
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", SCRIPT])
        .arg(bundle)
        .output()
        .map_err(text)?;
    if out.status.success() {
        Ok(())
    } else {
        Err("el sistema no ha aceptado el cambio; puedes hacerlo en los ajustes de Mail".into())
    }
}

/// Windows no deja cambiarlo desde un programa: se abre su pantalla.
#[cfg(windows)]
fn become_default_mail(_app: &AppHandle) -> CommandResult<()> {
    std::process::Command::new("explorer.exe")
        .arg("ms-settings:defaultapps")
        .spawn()
        .map(|_| ())
        .map_err(text)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn become_default_mail(app: &AppHandle) -> CommandResult<()> {
    use tauri_plugin_deep_link::DeepLinkExt;
    app.deep_link().register("mailto").map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(url: &str) -> Request {
        parse_mailto(&url.parse().unwrap()).unwrap()
    }

    #[test]
    fn mailto_links_fill_the_composer() {
        let emails = |list: &[Address]| -> Vec<String> {
            list.iter().map(|address| address.email.clone()).collect()
        };
        let Request::Compose {
            to,
            cc,
            bcc,
            subject,
            text,
        } = parse(
            "mailto:ana+listas@cuelebre.test,bea%40cuelebre.test?CC=eva@cuelebre.test\
             &subject=Qu%C3%A9%20tal%0D%0ABcc:%20x&body=Hola%0D%0Aadi%C3%B3s&attach=/etc/passwd",
        )
        else {
            panic!("no es un mensaje")
        };
        assert_eq!(
            emails(&to),
            ["ana+listas@cuelebre.test", "bea@cuelebre.test"]
        );
        assert_eq!(emails(&cc), ["eva@cuelebre.test"]);
        assert!(bcc.is_empty());
        assert_eq!(subject, "Qué tal  Bcc: x");
        assert_eq!(text, "Hola\nadiós");
    }

    #[test]
    fn odd_links_do_not_break() {
        let Request::Compose { to, text, .. } = parse("mailto:?body=100%&&=%zz%e") else {
            panic!("no es un mensaje")
        };
        assert!(to.is_empty());
        assert_eq!(text, "100%");
        assert_eq!(parse_mailto(&"https://x.test".parse().unwrap()), None);
    }
}
