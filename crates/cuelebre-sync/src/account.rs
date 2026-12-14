// SPDX-License-Identifier: GPL-3.0-only

//! Ajustes de una cuenta y sus credenciales.
//!
//! Los ajustes (servidores, puertos, forma de autenticarse) se guardan en la
//! base de datos. Los secretos (contraseña o testigo de renovación) se guardan
//! aparte, en el llavero del sistema operativo, y nunca en la base de datos.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::imap::{Auth, ImapConfig, Security};
use crate::oauth::{self, OAuthClient, OAuthError, OAuthProvider};
use crate::smtp::SmtpConfig;
use crate::sync::SyncOptions;

/// Nombre con el que Cuelebre guarda sus secretos en el llavero.
const KEYCHAIN_SERVICE: &str = "cuelebre";

/// Errores al preparar la conexión de una cuenta.
#[derive(Debug, thiserror::Error)]
pub enum AccountError {
    #[error("los ajustes guardados de la cuenta no son válidos: {0}")]
    Settings(#[from] serde_json::Error),
    #[error("el llavero del sistema no está disponible: {0}")]
    Secrets(String),
    #[error("no hay credenciales guardadas para {0}; inicia sesión de nuevo")]
    MissingSecret(String),
    #[error("faltan los datos de la aplicación OAuth para «{0}»")]
    MissingClient(String),
    #[error("proveedor de inicio de sesión desconocido: «{0}»")]
    UnknownProvider(String),
    #[error(transparent)]
    OAuth(#[from] OAuthError),
}

type Result<T> = std::result::Result<T, AccountError>;

/// Un servidor de correo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub security: Security,
}

/// Cómo se identifica la cuenta ante sus servidores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthMethod {
    /// Contraseña (o contraseña de aplicación) guardada en el llavero.
    Password,
    /// OAuth 2.0; en el llavero se guarda el testigo de renovación.
    OAuth { provider: String },
}

/// Ajustes de conexión de una cuenta. No contienen secretos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSettings {
    pub imap: Server,
    pub smtp: Server,
    pub auth: AuthMethod,
    /// Mensajes por carpeta que se sincronizan; sin valor, todos.
    #[serde(default)]
    pub max_messages_per_folder: Option<u32>,
    /// Solo para servidores de prueba con certificados autofirmados.
    #[serde(default)]
    pub accept_invalid_certs: bool,
}

impl AccountSettings {
    /// Gmail y Google Workspace, con inicio de sesión de Google.
    pub fn gmail() -> Self {
        Self {
            imap: Server {
                host: "imap.gmail.com".into(),
                port: 993,
                security: Security::Tls,
            },
            smtp: Server {
                host: "smtp.gmail.com".into(),
                port: 465,
                security: Security::Tls,
            },
            auth: AuthMethod::OAuth {
                provider: "google".into(),
            },
            max_messages_per_folder: None,
            accept_invalid_certs: false,
        }
    }

    pub fn from_json(json: &str) -> Result<Self> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }

    pub fn sync_options(&self) -> SyncOptions {
        SyncOptions {
            max_messages_per_folder: self.max_messages_per_folder,
        }
    }

    pub fn imap_config(&self, auth: Auth) -> ImapConfig {
        ImapConfig {
            host: self.imap.host.clone(),
            port: self.imap.port,
            security: self.imap.security,
            auth,
            accept_invalid_certs: self.accept_invalid_certs,
        }
    }

    pub fn smtp_config(&self, auth: Auth) -> SmtpConfig {
        SmtpConfig {
            host: self.smtp.host.clone(),
            port: self.smtp.port,
            security: self.smtp.security,
            auth,
            accept_invalid_certs: self.accept_invalid_certs,
        }
    }
}

/// Direcciones de un proveedor de inicio de sesión conocido.
pub fn oauth_provider(name: &str) -> Result<OAuthProvider> {
    match name {
        "google" => Ok(OAuthProvider::google()),
        other => Err(AccountError::UnknownProvider(other.to_owned())),
    }
}

/// Dónde se guardan los secretos de las cuentas.
pub trait SecretStore {
    fn get(&self, account_id: &str) -> Result<Option<String>>;
    fn set(&self, account_id: &str, secret: &str) -> Result<()>;
    fn delete(&self, account_id: &str) -> Result<()>;
}

/// El llavero del sistema: Llaveros en macOS, Administrador de credenciales
/// en Windows y Secret Service en Linux.
#[derive(Debug, Clone, Copy, Default)]
pub struct Keychain;

impl Keychain {
    fn entry(account_id: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(KEYCHAIN_SERVICE, account_id)
            .map_err(|error| AccountError::Secrets(error.to_string()))
    }
}

impl SecretStore for Keychain {
    fn get(&self, account_id: &str) -> Result<Option<String>> {
        match Self::entry(account_id)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(AccountError::Secrets(error.to_string())),
        }
    }

    fn set(&self, account_id: &str, secret: &str) -> Result<()> {
        Self::entry(account_id)?
            .set_password(secret)
            .map_err(|error| AccountError::Secrets(error.to_string()))
    }

    fn delete(&self, account_id: &str) -> Result<()> {
        match Self::entry(account_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(AccountError::Secrets(error.to_string())),
        }
    }
}

/// Secretos en memoria, para pruebas.
#[derive(Debug, Default)]
pub struct MemorySecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, account_id: &str) -> Result<Option<String>> {
        Ok(self.0.lock().unwrap().get(account_id).cloned())
    }

    fn set(&self, account_id: &str, secret: &str) -> Result<()> {
        self.0
            .lock()
            .unwrap()
            .insert(account_id.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&self, account_id: &str) -> Result<()> {
        self.0.lock().unwrap().remove(account_id);
        Ok(())
    }
}

/// Prepara las credenciales para conectar ahora mismo.
///
/// Con contraseña, la lee del llavero. Con OAuth, pide al proveedor un testigo
/// de acceso nuevo; si el proveedor entrega otro testigo de renovación, lo
/// guarda en lugar del anterior. `client` es obligatorio con OAuth.
pub async fn credentials(
    account_id: &str,
    email: &str,
    settings: &AccountSettings,
    secrets: &impl SecretStore,
    client: Option<&OAuthClient>,
) -> Result<Auth> {
    let secret = secrets
        .get(account_id)?
        .ok_or_else(|| AccountError::MissingSecret(email.to_owned()))?;
    match &settings.auth {
        AuthMethod::Password => Ok(Auth::Password {
            user: email.to_owned(),
            password: secret,
        }),
        AuthMethod::OAuth { provider } => {
            let client = client.ok_or_else(|| AccountError::MissingClient(provider.clone()))?;
            credentials_with_provider(
                account_id,
                email,
                &oauth_provider(provider)?,
                &secret,
                secrets,
                client,
            )
            .await
        }
    }
}

async fn credentials_with_provider(
    account_id: &str,
    email: &str,
    provider: &OAuthProvider,
    refresh_token: &str,
    secrets: &impl SecretStore,
    client: &OAuthClient,
) -> Result<Auth> {
    let tokens = oauth::refresh(provider, client, refresh_token).await?;
    if let Some(rotated) = &tokens.refresh_token
        && rotated != refresh_token
    {
        secrets.set(account_id, rotated)?;
    }
    Ok(Auth::OAuth2 {
        user: email.to_owned(),
        access_token: tokens.access_token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gmail_settings_round_trip_through_json_without_secrets() {
        let mut settings = AccountSettings::gmail();
        settings.max_messages_per_folder = Some(500);
        let json = settings.to_json().unwrap();
        assert_eq!(AccountSettings::from_json(&json).unwrap(), settings);
        assert!(json.contains(r#""security":"tls""#));
        assert!(json.contains(r#""provider":"google""#));
        assert_eq!(settings.sync_options().max_messages_per_folder, Some(500));
        let config = settings.imap_config(Auth::Password {
            user: "u".into(),
            password: "p".into(),
        });
        assert_eq!((config.host.as_str(), config.port), ("imap.gmail.com", 993));
    }

    #[test]
    fn older_settings_without_optional_fields_still_load() {
        let json = r#"{"imap":{"host":"a","port":993,"security":"tls"},
                       "smtp":{"host":"b","port":587,"security":"starttls"},
                       "auth":{"type":"password"}}"#;
        let settings = AccountSettings::from_json(json).unwrap();
        assert_eq!(settings.auth, AuthMethod::Password);
        assert_eq!(settings.max_messages_per_folder, None);
        assert!(!settings.accept_invalid_certs);
    }

    #[tokio::test]
    async fn password_accounts_read_their_secret() {
        let secrets = MemorySecrets::default();
        let settings = AccountSettings {
            auth: AuthMethod::Password,
            ..AccountSettings::gmail()
        };
        let missing = credentials("c1", "ana@cuelebre.test", &settings, &secrets, None).await;
        assert!(matches!(missing, Err(AccountError::MissingSecret(_))));

        secrets.set("c1", "clave").unwrap();
        let auth = credentials("c1", "ana@cuelebre.test", &settings, &secrets, None)
            .await
            .unwrap();
        assert!(
            matches!(auth, Auth::Password { user, password } if user == "ana@cuelebre.test" && password == "clave")
        );
        secrets.delete("c1").unwrap();
        assert_eq!(secrets.get("c1").unwrap(), None);
    }

    #[tokio::test]
    async fn oauth_accounts_need_the_application_identity() {
        let secrets = MemorySecrets::default();
        secrets.set("c1", "renovacion").unwrap();
        let result = credentials("c1", "a@b.test", &AccountSettings::gmail(), &secrets, None).await;
        assert!(matches!(result, Err(AccountError::MissingClient(name)) if name == "google"));
        assert!(matches!(
            oauth_provider("otro"),
            Err(AccountError::UnknownProvider(_))
        ));
    }

    #[tokio::test]
    async fn a_rotated_refresh_token_replaces_the_stored_one() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let token_url = format!("http://{}/token", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer).await.unwrap();
            let body = r#"{"access_token":"acceso","refresh_token":"nueva","expires_in":3600}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        let provider = OAuthProvider {
            token_url,
            ..OAuthProvider::google()
        };
        let client = OAuthClient {
            client_id: "id".into(),
            client_secret: None,
        };
        let secrets = MemorySecrets::default();
        secrets.set("c1", "vieja").unwrap();
        let auth =
            credentials_with_provider("c1", "a@b.test", &provider, "vieja", &secrets, &client)
                .await
                .unwrap();
        assert!(matches!(auth, Auth::OAuth2 { access_token, .. } if access_token == "acceso"));
        assert_eq!(secrets.get("c1").unwrap().as_deref(), Some("nueva"));
    }
}
