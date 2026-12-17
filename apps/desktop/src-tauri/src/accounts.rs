// SPDX-License-Identifier: GPL-3.0-only

//! Añadir cuentas de correo que entran con contraseña (IMAP y SMTP).

use cuelebre_sync::account::{AccountSettings, AuthMethod, Keychain, SecretStore, Server};
use cuelebre_sync::discover::{self, Discovery};
use cuelebre_sync::imap::{Auth, Security};
use serde::Deserialize;
use tauri::State;

use crate::AppState;
use crate::commands::{AccountView, CommandResult, text, with_store};

/// Propone los servidores de una dirección. Solo sale del equipo el dominio,
/// hacia la base pública de Thunderbird, y solo si no es un proveedor conocido.
#[tauri::command]
pub async fn discover_account(email: String) -> CommandResult<Discovery> {
    discover::discover(&email, true)
        .await
        .ok_or_else(|| "eso no parece una dirección de correo".into())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAccount {
    email: String,
    name: String,
    username: String,
    password: String,
    imap: Server,
    smtp: Server,
}

/// Verdadero si el servidor está en este mismo equipo.
fn is_local(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

fn checked(server: &Server, what: &str) -> CommandResult<Server> {
    let host = server.host.trim().to_ascii_lowercase();
    if !discover::is_host(&host) && !is_local(&host) {
        return Err(format!("el servidor de {what} no es un nombre válido"));
    }
    if server.port == 0 {
        return Err(format!("el puerto del servidor de {what} no es válido"));
    }
    // Sin cifrar, la contraseña viajaría a la vista de cualquiera.
    if server.security == Security::None && !is_local(&host) {
        return Err(format!(
            "el servidor de {what} tiene que usar una conexión cifrada"
        ));
    }
    Ok(Server {
        host,
        ..server.clone()
    })
}

/// Comprueba que se puede entrar en los dos servidores y, solo entonces,
/// guarda la cuenta (la contraseña, en el llavero del sistema) y empieza a
/// sincronizarla.
#[tauri::command]
pub async fn add_mail_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account: NewAccount,
) -> CommandResult<AccountView> {
    let email = account.email.trim().to_owned();
    if discover::domain_of(&email).is_none() && !email.ends_with("@localhost") {
        return Err("eso no parece una dirección de correo".into());
    }
    if account.password.is_empty() {
        return Err("falta la contraseña".into());
    }
    let username = account.username.trim();
    let settings = AccountSettings {
        imap: checked(&account.imap, "entrada")?,
        smtp: checked(&account.smtp, "salida")?,
        auth: AuthMethod::Password,
        username: (!username.is_empty() && username != email).then(|| username.to_owned()),
        max_messages_per_folder: None,
        skip_virtual_folders: false,
        accept_invalid_certs: false,
    };
    let auth = Auth::Password {
        user: settings.username.clone().unwrap_or_else(|| email.clone()),
        password: account.password.clone(),
    };
    discover::check(&settings, auth).await.map_err(text)?;

    Keychain.set(&email, &account.password).map_err(text)?;
    let json = settings.to_json().map_err(text)?;
    let name = account.name.trim().to_owned();
    let saved = with_store(&state, |store| {
        let previous = store.account(&email)?;
        let already_there = previous.is_some();
        let name = if name.is_empty() {
            previous
                .map(|account| account.display_name)
                .unwrap_or_default()
        } else {
            name
        };
        store.upsert_account(&email, &email, &name)?;
        store.set_account_settings(&email, "imap", &json)?;
        Ok((store.account(&email)?, already_there))
    })?;
    let (Some(saved), already_there) = saved else {
        return Err("no se pudo guardar la cuenta".into());
    };
    // Una cuenta que ya existía conserva su hilo de sincronización, que usará
    // los ajustes nuevos la próxima vez que arranque Cuelebre.
    if !already_there {
        crate::sync::spawn(
            app,
            state.db_path.clone(),
            saved.clone(),
            state.status.clone(),
        );
    }
    Ok(saved.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(host: &str, port: u16, security: Security) -> Server {
        Server {
            host: host.into(),
            port,
            security,
        }
    }

    #[test]
    fn passwords_never_travel_in_the_clear() {
        assert!(checked(&server("imap.x.example", 143, Security::None), "entrada").is_err());
        assert!(checked(&server("127.0.0.1", 31143, Security::None), "entrada").is_ok());
        assert!(checked(&server("imap.x.example", 993, Security::Tls), "entrada").is_ok());
        assert_eq!(
            checked(&server(" IMAP.x.example ", 993, Security::Tls), "entrada")
                .unwrap()
                .host,
            "imap.x.example"
        );
        for wrong in ["", "imap x", "a/b", "usuario@servidor", "x..y"] {
            assert!(checked(&server(wrong, 993, Security::Tls), "salida").is_err());
        }
        assert!(checked(&server("imap.x.example", 0, Security::Tls), "salida").is_err());
    }
}
