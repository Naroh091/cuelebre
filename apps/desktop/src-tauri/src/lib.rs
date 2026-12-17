// SPDX-License-Identifier: GPL-3.0-only

//! Aplicación de escritorio de Cuelebre.
//!
//! Este proceso es el anfitrión del ADR 0002 mientras la ventana está abierta:
//! es el único que abre la base de datos, mantiene las cuentas sincronizadas y
//! atiende a la interfaz.

mod attachments;
mod commands;
mod drafts;
#[cfg(target_os = "macos")]
mod menu;
mod outbox;
mod sync;

use std::path::PathBuf;
use std::sync::Mutex;

use cuelebre_core::Store;
use tauri::Manager;

/// Estado compartido por las órdenes de la interfaz.
pub struct AppState {
    /// Conexión de la interfaz: lecturas y encolado de tareas. Cada cuenta en
    /// sincronización usa su propia conexión.
    store: Mutex<Store>,
    status: sync::StatusBoard,
    outbox: outbox::Outbox,
    db_path: PathBuf,
    /// Turno para descargar adjuntos.
    downloads: tokio::sync::Mutex<()>,
}

/// Dónde está la base de datos: `CUELEBRE_DB` si se indica, o la carpeta de
/// datos de la aplicación.
fn database_path(app: &tauri::App) -> Result<PathBuf, Box<dyn std::error::Error>> {
    if let Some(path) = std::env::var_os("CUELEBRE_DB") {
        return Ok(PathBuf::from(path));
    }
    let dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("cuelebre.db"))
}

/// Verdadero si la dirección es de la propia aplicación y no de fuera.
fn is_app_url(url: &tauri::Url) -> bool {
    match url.scheme() {
        "tauri" | "about" | "data" | "blob" => true,
        "http" | "https" => matches!(
            url.host_str(),
            Some("localhost" | "tauri.localhost" | "127.0.0.1")
        ),
        _ => false,
    }
}

/// Abre en el navegador del sistema un enlace pulsado en un correo. Solo se
/// aceptan enlaces web y de correo: nada de ficheros ni de otros programas.
fn open_external(url: &tauri::Url) {
    if matches!(url.scheme(), "http" | "https" | "mailto") {
        cuelebre_sync::account::open_in_browser(url.as_str());
    }
}

/// Crea la ventana principal. La ventana nunca sale de la aplicación: lo que
/// apunte fuera se abre en el navegador del sistema.
fn open_main_window(app: &tauri::App) -> tauri::Result<()> {
    let window = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::default())
        .title("Cuelebre")
        .inner_size(1440.0, 900.0)
        .min_inner_size(1100.0, 700.0)
        // Los ficheros que se sueltan los recibe la interfaz, con su contenido:
        // así nunca maneja rutas del disco.
        .disable_drag_drop_handler()
        .on_new_window(|url, _features| {
            open_external(&url);
            tauri::webview::NewWindowResponse::Deny
        })
        .on_navigation(|url| {
            if is_app_url(url) {
                return true;
            }
            open_external(url);
            false
        });
    // En macOS no hay barra de título: los tres botones flotan sobre la
    // cabecera, que les deja sitio y sirve para mover la ventana. Su centro
    // queda a 25 puntos del borde, que va bien con todas las alturas que puede
    // tener la cabecera (`--hh` en `tokens.css`).
    #[cfg(target_os = "macos")]
    let window = window
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(18.0, 27.0));
    window.build()?;
    Ok(())
}

pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu::build).on_menu_event(menu::on_event);
    builder
        .setup(|app| {
            let path = database_path(app)?;
            let store = Store::open(&path)?;
            // Lo que se quedó a medias la última vez se conserva y sube.
            store.close_all_drafts()?;
            let accounts = store.accounts()?;
            let status = sync::StatusBoard::default();
            for account in accounts {
                sync::spawn(app.handle().clone(), path.clone(), account, status.clone());
            }
            app.manage(AppState {
                store: Mutex::new(store),
                status,
                outbox: outbox::Outbox::default(),
                db_path: path,
                downloads: tokio::sync::Mutex::new(()),
            });
            attachments::prune(app.handle());
            open_main_window(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_accounts,
            commands::list_folders,
            commands::list_threads,
            commands::get_thread,
            commands::search_threads,
            commands::set_mark,
            commands::trash_messages,
            commands::move_messages,
            commands::undo_tasks,
            commands::sync_status,
            commands::can_add_gmail_account,
            commands::add_gmail_account,
            commands::remove_account,
            commands::set_account_identity,
            commands::list_settings,
            commands::set_setting,
            commands::report_ui_error,
            drafts::list_local_drafts,
            drafts::save_draft,
            drafts::open_draft,
            drafts::resume_draft,
            drafts::release_draft,
            drafts::close_draft,
            drafts::discard_draft,
            drafts::attach_file,
            drafts::attach_from_message,
            drafts::detach_file,
            drafts::draft_file_data,
            outbox::send_draft,
            outbox::cancel_send,
            drafts::suggest_addresses,
            attachments::attachment_data,
            attachments::save_attachment,
            attachments::open_attachment,
        ])
        .build(tauri::generate_context!())
        .expect("no se pudo iniciar Cuelebre")
        .run(|app, event| {
            // Al cerrar la última ventana se espera al correo que falte por salir.
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
                outbox::quit(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::is_app_url;

    #[test]
    fn only_the_app_itself_may_load_in_the_window() {
        let url = |text: &str| text.parse::<tauri::Url>().unwrap();
        assert!(is_app_url(&url("tauri://localhost/index.html")));
        assert!(is_app_url(&url("http://localhost:1420/")));
        assert!(is_app_url(&url("about:srcdoc")));
        assert!(!is_app_url(&url("https://example.com/")));
        assert!(!is_app_url(&url("file:///etc/passwd")));
        assert!(!is_app_url(&url("mailto:ana@cuelebre.test")));
    }
}
