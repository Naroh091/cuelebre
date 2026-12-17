// SPDX-License-Identifier: GPL-3.0-only

//! Barra de menús de macOS. Además de ser lo habitual en el sistema, hace que
//! los atajos funcionen con el foco dentro de un correo HTML: va en un marco
//! aislado y sus teclas no llegan a la interfaz.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem as Item, Submenu, WINDOW_SUBMENU_ID};
use tauri::{AppHandle, Emitter, Wry};

/// Aviso a la interfaz de que se ha elegido una orden del menú.
const COMMAND_EVENT: &str = "cuelebre://command";

/// Órdenes propias: identificador (el mismo que usa la interfaz), texto y atajo.
const COMMANDS: &[(&str, &str, &str)] = &[
    ("new", "Redactar", "Cmd+N"),
    ("reply", "Responder", "Cmd+R"),
    ("replyAll", "Responder a todos", "Cmd+Shift+R"),
    // Esta la atiende la interfaz. WebKit no la pasa al menú, así que no
    // funciona con el foco dentro de un correo HTML.
    ("trash", "Eliminar", "Backspace"),
];

/// Esta va en el menú de la aplicación, donde la pone macOS.
const PREFS: &str = "prefs";
/// Salir: no es la orden del sistema porque puede quedar correo por enviar.
const QUIT: &str = "quit";

pub fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let separator = || Item::separator(app);
    let message = Submenu::new(app, "Mensaje", true)?;
    for (id, label, keys) in COMMANDS {
        message.append(&MenuItem::with_id(app, *id, *label, true, Some(*keys))?)?;
    }
    Menu::with_items(
        app,
        &[
            &Submenu::with_items(
                app,
                "Cuelebre",
                true,
                &[
                    &Item::about(app, Some("Acerca de Cuelebre"), None)?,
                    &separator()?,
                    &MenuItem::with_id(app, PREFS, "Preferencias…", true, Some("Cmd+,"))?,
                    &separator()?,
                    &Item::services(app, Some("Servicios"))?,
                    &separator()?,
                    &Item::hide(app, Some("Ocultar Cuelebre"))?,
                    &Item::hide_others(app, Some("Ocultar otros"))?,
                    &Item::show_all(app, Some("Mostrar todo"))?,
                    &separator()?,
                    &MenuItem::with_id(app, QUIT, "Salir de Cuelebre", true, Some("Cmd+Q"))?,
                ],
            )?,
            &Submenu::with_items(
                app,
                "Edición",
                true,
                &[
                    &Item::undo(app, Some("Deshacer"))?,
                    &Item::redo(app, Some("Rehacer"))?,
                    &separator()?,
                    &Item::cut(app, Some("Cortar"))?,
                    &Item::copy(app, Some("Copiar"))?,
                    &Item::paste(app, Some("Pegar"))?,
                    &Item::select_all(app, Some("Seleccionar todo"))?,
                ],
            )?,
            &message,
            &Submenu::with_id_and_items(
                app,
                WINDOW_SUBMENU_ID,
                "Ventana",
                true,
                &[
                    &Item::minimize(app, Some("Minimizar"))?,
                    &Item::maximize(app, Some("Zoom"))?,
                    &Item::fullscreen(app, Some("Pantalla completa"))?,
                    &separator()?,
                    &Item::close_window(app, Some("Cerrar ventana"))?,
                ],
            )?,
        ],
    )
}

/// Pasa a la interfaz las órdenes propias; las del sistema las atiende macOS.
pub fn on_event(app: &AppHandle, event: tauri::menu::MenuEvent) {
    let id = event.id().as_ref();
    if id == QUIT {
        crate::outbox::quit(app);
        return;
    }
    if id == PREFS || COMMANDS.iter().any(|(command, _, _)| *command == id) {
        let _ = app.emit(COMMAND_EVENT, id);
    }
}
