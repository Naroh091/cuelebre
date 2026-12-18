// SPDX-License-Identifier: GPL-3.0-only

//! Aplicación de escritorio de Cuelebre.
//!
//! Este proceso es el anfitrión del ADR 0002 mientras la ventana está abierta:
//! es el único que abre la base de datos, mantiene las cuentas sincronizadas y
//! atiende a la interfaz.

mod accounts;
mod ai;
mod attachments;
mod commands;
mod drafts;
mod host;
mod index;
#[cfg(target_os = "macos")]
mod menu;
mod notify;
mod outbox;
mod search;
mod sync;
mod system;
mod views;

use std::path::PathBuf;
use std::sync::Mutex;

use cuelebre_core::Store;
use tauri::{AppHandle, Manager};
use tauri_plugin_deep_link::DeepLinkExt;

/// Estado compartido por las órdenes de la interfaz.
pub struct AppState {
    /// Conexión de la interfaz: lecturas y encolado de tareas. Cada cuenta en
    /// sincronización usa su propia conexión.
    store: Mutex<Store>,
    status: sync::StatusBoard,
    outbox: outbox::Outbox,
    /// Lo que se ha pedido desde fuera de la ventana y aún no se ha atendido.
    requests: Mutex<Vec<system::Request>>,
    db_path: PathBuf,
    /// Búsquedas en marcha en los servidores.
    searches: Mutex<Vec<tauri::async_runtime::JoinHandle<()>>>,
    /// Turno para descargar adjuntos.
    downloads: tokio::sync::Mutex<()>,
    /// IA con las claves del usuario.
    ai: ai::AiState,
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

/// Atiende un enlace pulsado en un correo: los de correo abren el redactor y
/// los web, el navegador. Nada de ficheros ni de otros programas.
fn open_external(app: &AppHandle, url: &tauri::Url) {
    if !system::open_mailto(app, url) && matches!(url.scheme(), "http" | "https") {
        cuelebre_sync::account::open_in_browser(url.as_str());
    }
}

/// Crea la ventana principal. La ventana nunca sale de la aplicación: lo que
/// apunte fuera se abre en el navegador del sistema.
fn open_main_window(app: &tauri::App, visible: bool) -> tauri::Result<()> {
    let (for_window, for_links) = (app.handle().clone(), app.handle().clone());
    let window = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::default())
        .title("Cuelebre")
        .inner_size(1440.0, 900.0)
        .min_inner_size(1100.0, 700.0)
        // Los ficheros que se sueltan los recibe la interfaz, con su contenido:
        // así nunca maneja rutas del disco.
        .disable_drag_drop_handler()
        .visible(visible)
        .on_new_window(move |url, _features| {
            open_external(&for_window, &url);
            tauri::webview::NewWindowResponse::Deny
        })
        .on_navigation(move |url| {
            if is_app_url(url) {
                return true;
            }
            open_external(&for_links, url);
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
    // Con otra base de datos (pruebas) puede haber varias copias abiertas.
    let builder = if std::env::var_os("CUELEBRE_DB").is_none() {
        builder.plugin(tauri_plugin_single_instance::init(|app, args, _dir| {
            let mut asked = false;
            for url in args.iter().filter_map(|arg| arg.parse().ok()) {
                asked |= system::open_mailto(app, &url);
            }
            if !asked {
                system::show_window(app);
            }
        }))
    } else {
        builder
    };
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![system::HIDDEN]),
        ))
        .on_window_event(|window, event| {
            // Cerrar la ventana no es salir: se sigue recibiendo correo.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && system::stays_open(window.app_handle())
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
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
                requests: Mutex::default(),
                searches: Mutex::default(),
                db_path: path,
                downloads: tokio::sync::Mutex::new(()),
                ai: ai::AiState::default(),
            });
            attachments::prune(app.handle());
            index::start_all(app.handle());
            host::start(app.handle());
            let hidden = std::env::args().any(|argument| argument == system::HIDDEN);
            open_main_window(app, !hidden)?;
            system::build_tray(app.handle())?;
            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    system::open_mailto(&handle, &url);
                }
            });
            if let Ok(Some(urls)) = app.deep_link().get_current() {
                for url in urls {
                    system::open_mailto(app.handle(), &url);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            views::views_list,
            views::view_source,
            views::view_create,
            views::view_update,
            views::view_grant,
            views::view_pin,
            views::view_delete,
            views::view_revisions,
            views::view_restore,
            views::view_chat,
            views::view_chat_save,
            views::view_call,
            views::view_export,
            views::view_inspect,
            views::view_import,
            views::view_build,
            views::view_build_forget,
            views::view_preview_report,
            host::agents_info,
            host::agents_list,
            host::agent_create,
            host::agent_update,
            host::agent_revoke,
            host::agents_audit,
            host::approvals_pending,
            host::approval_resolve,
            index::ai_index_status,
            index::ai_index_now,
            index::ai_test_embeddings,
            index::search_hybrid,
            ai::ai_config,
            ai::ai_save_options,
            ai::ai_save_endpoint,
            ai::ai_remove_endpoint,
            ai::ai_test_endpoint,
            ai::ai_usage,
            ai::ai_cancel,
            ai::ai_summary,
            ai::ai_summarize,
            ai::ai_digest,
            ai::ai_draft,
            ai::ai_rewrite,
            ai::ai_quick_replies,
            ai::ai_triage,
            ai::ai_triage_now,
            ai::ai_ask,
            ai::ai_forget_chat,
            ai::ai_confirm,
            commands::list_accounts,
            commands::list_folders,
            commands::list_threads,
            commands::get_thread,
            commands::search_threads,
            accounts::discover_account,
            accounts::add_mail_account,
            search::search_server,
            search::cancel_search,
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
            system::take_requests,
            system::set_unread,
            system::system_state,
            system::change_system,
            outbox::send_draft,
            outbox::cancel_send,
            drafts::suggest_addresses,
            attachments::attachment_data,
            attachments::save_attachment,
            attachments::open_attachment,
        ])
        .build(tauri::generate_context!())
        .expect("no se pudo iniciar Cuelebre")
        .run(|app, event| match event {
            // Al cerrar la última ventana se espera al correo que falte por salir.
            tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } => {
                api.prevent_exit();
                outbox::quit(app);
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => system::show_window(app),
            _ => {}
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
