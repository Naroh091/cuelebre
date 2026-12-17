// SPDX-License-Identifier: GPL-3.0-only

//! Conexión IMAP: transporte, autenticación y listado de carpetas.
//!
//! Este módulo es la única parte del motor que conoce `async-imap` (ADR 0001).

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_imap::extensions::idle::IdleResponse;
use async_imap::types::NameAttribute;
use cuelebre_core::FolderRole;
use futures::TryStreamExt;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// Cómo se protege la conexión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// TLS desde el primer byte (puerto 993).
    Tls,
    /// Conexión en claro que se eleva a TLS con STARTTLS (puerto 143).
    StartTls,
    /// Sin cifrar. Solo para pruebas locales.
    None,
}

/// Credenciales de la cuenta.
#[derive(Clone)]
pub enum Auth {
    Password {
        user: String,
        password: String,
    },
    /// XOAUTH2 con un token de acceso ya vigente.
    OAuth2 {
        user: String,
        access_token: String,
    },
}

// Las credenciales no deben acabar en un registro por un `{:?}` descuidado.
impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Password { user, .. } => write!(f, "Password({user}, ***)"),
            Self::OAuth2 { user, .. } => write!(f, "OAuth2({user}, ***)"),
        }
    }
}

/// Parámetros de conexión de una cuenta.
#[derive(Debug, Clone)]
pub struct ImapConfig {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub auth: Auth,
    /// Acepta cualquier certificado. Solo para servidores propios con
    /// certificado autofirmado; el usuario debe activarlo de forma explícita.
    pub accept_invalid_certs: bool,
}

/// Errores de conexión y de protocolo.
#[derive(Debug, thiserror::Error)]
pub enum ImapError {
    #[error("no se pudo conectar con {host}:{port}: {source}")]
    Connect {
        host: String,
        port: u16,
        source: std::io::Error,
    },
    #[error("tiempo de espera agotado al conectar con {host}:{port}")]
    Timeout { host: String, port: u16 },
    #[error("error de TLS: {0}")]
    Tls(String),
    #[error("el servidor rechazó las credenciales: {0}")]
    Auth(String),
    #[error("el servidor no admite {0}")]
    Unsupported(&'static str),
    #[error("error de IMAP: {0}")]
    Protocol(#[from] async_imap::error::Error),
    #[error("error de entrada/salida: {0}")]
    Io(#[from] std::io::Error),
}

type Result<T> = std::result::Result<T, ImapError>;

/// Flujo de bytes sobre el que corre IMAP, con o sin TLS.
pub trait Transport: AsyncRead + AsyncWrite + Unpin + Send + fmt::Debug {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + fmt::Debug> Transport for T {}

pub(crate) type RawSession = async_imap::Session<Box<dyn Transport>>;

/// Una carpeta tal como la anuncia el servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFolder {
    pub path: String,
    pub delimiter: Option<String>,
    pub role: Option<FolderRole>,
    /// Falso para carpetas que solo contienen otras carpetas (`\Noselect`).
    pub selectable: bool,
}

/// Verificador que acepta cualquier certificado. Ver `ImapConfig::accept_invalid_certs`.
#[derive(Debug)]
struct AcceptAnyCert(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AcceptAnyCert {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn tls_connector(accept_invalid_certs: bool) -> Result<TlsConnector> {
    use rustls_platform_verifier::BuilderVerifierExt;

    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|err| ImapError::Tls(err.to_string()))?;
    let config = if accept_invalid_certs {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAnyCert(provider)))
            .with_no_client_auth()
    } else {
        builder
            .with_platform_verifier()
            .map_err(|err| ImapError::Tls(err.to_string()))?
            .with_no_client_auth()
    };
    Ok(TlsConnector::from(Arc::new(config)))
}

async fn tls_handshake(config: &ImapConfig, tcp: TcpStream) -> Result<Box<dyn Transport>> {
    let name = ServerName::try_from(config.host.clone())
        .map_err(|err| ImapError::Tls(format!("nombre de servidor no válido: {err}")))?;
    let stream = tls_connector(config.accept_invalid_certs)?
        .connect(name, tcp)
        .await
        .map_err(|err| ImapError::Tls(err.to_string()))?;
    Ok(Box::new(stream))
}

/// Lo que dijo el servidor al rechazar la entrada, sin el envoltorio de la
/// biblioteca: de `no response: code: None, info: Some("x")` queda `x`.
fn server_words(error: &str) -> String {
    error
        .split_once("info: Some(\"")
        .and_then(|(_, rest)| rest.rsplit_once("\")"))
        .map_or_else(
            || error.to_owned(),
            |(words, _)| words.replace("\\\"", "\""),
        )
}

struct XOAuth2(String);

impl async_imap::Authenticator for XOAuth2 {
    type Response = String;

    fn process(&mut self, _challenge: &[u8]) -> Self::Response {
        // Tras un fallo el servidor envía un segundo reto con el motivo y
        // espera una respuesta vacía antes de devolver el error.
        std::mem::take(&mut self.0)
    }
}

fn xoauth2_response(user: &str, access_token: &str) -> String {
    format!("user={user}\x01auth=Bearer {access_token}\x01\x01")
}

fn role_of(path: &str, attributes: &[NameAttribute<'_>]) -> Option<FolderRole> {
    if path.eq_ignore_ascii_case("INBOX") {
        return Some(FolderRole::Inbox);
    }
    attributes.iter().find_map(|attribute| match attribute {
        NameAttribute::All => Some(FolderRole::All),
        NameAttribute::Archive => Some(FolderRole::Archive),
        NameAttribute::Drafts => Some(FolderRole::Drafts),
        NameAttribute::Flagged => Some(FolderRole::Flagged),
        NameAttribute::Junk => Some(FolderRole::Junk),
        NameAttribute::Sent => Some(FolderRole::Sent),
        NameAttribute::Trash => Some(FolderRole::Trash),
        NameAttribute::Extension(name) if name.eq_ignore_ascii_case("\\Important") => {
            Some(FolderRole::Important)
        }
        _ => None,
    })
}

/// Escribe una lista ordenada de UID como conjunto IMAP: `1:3,7,9:10`.
pub(crate) fn uid_set(uids: &[u32]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut iter = uids.iter().copied();
    let Some(mut start) = iter.next() else {
        return String::new();
    };
    let mut end = start;
    let mut flush = |start: u32, end: u32| {
        parts.push(if start == end {
            start.to_string()
        } else {
            format!("{start}:{end}")
        });
    };
    for uid in iter {
        if uid == end + 1 {
            end = uid;
        } else {
            flush(start, end);
            start = uid;
            end = uid;
        }
    }
    flush(start, end);
    parts.join(",")
}

/// Por qué terminó una espera con IDLE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleOutcome {
    /// El servidor avisó de un cambio en la carpeta.
    Changed,
    /// Pasó el tiempo máximo sin avisos.
    TimedOut,
    /// Quien esperaba pidió salir antes de tiempo.
    Woken,
}

/// Hasta dónde se conoce una carpeta: lo que el servidor dijo de ella al
/// terminar la última sincronización.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownState {
    pub uid_next: Option<u32>,
    pub highest_modseq: Option<u64>,
}

/// Una sesión IMAP autenticada.
pub struct ImapSession {
    pub(crate) session: RawSession,
    capabilities: Vec<String>,
}

impl ImapSession {
    /// Conecta, negocia TLS según la configuración e inicia sesión.
    pub async fn connect(config: &ImapConfig) -> Result<Self> {
        let (host, port) = (config.host.clone(), config.port);
        let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host.as_str(), port)))
            .await
            .map_err(|_| ImapError::Timeout {
                host: host.clone(),
                port,
            })?
            .map_err(|source| ImapError::Connect { host, port, source })?;
        tcp.set_nodelay(true)?;

        let client = match config.security {
            Security::Tls => {
                let mut client = async_imap::Client::new(tls_handshake(config, tcp).await?);
                client.read_response().await?;
                client
            }
            Security::None => {
                let mut client = async_imap::Client::new(Box::new(tcp) as Box<dyn Transport>);
                client.read_response().await?;
                client
            }
            Security::StartTls => {
                let mut plain = async_imap::Client::new(tcp);
                plain.read_response().await?;
                plain
                    .run_command_and_check_ok("STARTTLS", None)
                    .await
                    .map_err(|_| ImapError::Unsupported("STARTTLS"))?;
                // Tras STARTTLS no hay saludo nuevo: se sigue sobre el canal cifrado.
                async_imap::Client::new(tls_handshake(config, plain.into_inner()).await?)
            }
        };

        let mut session = match &config.auth {
            Auth::Password { user, password } => client
                .login(user, password)
                .await
                .map_err(|(err, _)| ImapError::Auth(server_words(&err.to_string())))?,
            Auth::OAuth2 { user, access_token } => client
                .authenticate("XOAUTH2", XOAuth2(xoauth2_response(user, access_token)))
                .await
                .map_err(|(err, _)| ImapError::Auth(server_words(&err.to_string())))?,
        };

        let capabilities = session
            .capabilities()
            .await?
            .iter()
            .map(|cap| format!("{cap:?}"))
            .collect::<Vec<_>>();
        let capabilities = normalize_capabilities(&capabilities);
        Ok(Self {
            session,
            capabilities,
        })
    }

    /// Indica si el servidor anuncia una capacidad, por ejemplo `CONDSTORE`.
    pub fn has_capability(&self, name: &str) -> bool {
        self.capabilities
            .iter()
            .any(|cap| cap.eq_ignore_ascii_case(name))
    }

    /// Todas las carpetas de la cuenta.
    pub async fn list_folders(&mut self) -> Result<Vec<RemoteFolder>> {
        let names: Vec<_> = self
            .session
            .list(Some(""), Some("*"))
            .await?
            .try_collect()
            .await?;
        let mut folders: Vec<RemoteFolder> = names
            .iter()
            .map(|name| RemoteFolder {
                path: name.name().to_owned(),
                delimiter: name.delimiter().map(str::to_owned),
                role: role_of(name.name(), name.attributes()),
                selectable: !name
                    .attributes()
                    .iter()
                    .any(|attribute| matches!(attribute, NameAttribute::NoSelect)),
            })
            .collect();
        folders.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(folders)
    }

    /// Espera con IDLE (RFC 2177) a que cambie algo en una carpeta.
    ///
    /// Consume la sesión porque mientras dura la espera no admite otras
    /// órdenes; la devuelve al terminar. Si hay un error la conexión se da por
    /// perdida y hay que volver a conectar. `timeout` debe quedar por debajo
    /// de los 29 minutos que los servidores toleran sin actividad.
    pub async fn idle(self, folder: &str, timeout: Duration) -> Result<(Self, IdleOutcome)> {
        self.idle_until(folder, timeout, std::future::pending(), None)
            .await
    }

    /// Como [`ImapSession::idle`], pero la espera termina también cuando lo
    /// hace `wake`, sin perder la conexión.
    ///
    /// IDLE solo avisa de lo que ocurre mientras dura. Para no perder lo que
    /// llegó entre la última sincronización y este momento, `known` indica el
    /// estado que se conoce de la carpeta: si el servidor ya muestra otro, se
    /// devuelve [`IdleOutcome::Changed`] sin esperar.
    pub async fn idle_until(
        mut self,
        folder: &str,
        timeout: Duration,
        wake: impl Future<Output = ()>,
        known: Option<KnownState>,
    ) -> Result<(Self, IdleOutcome)> {
        if !self.has_capability("IDLE") {
            return Err(ImapError::Unsupported("IDLE"));
        }
        let mailbox = if self.has_capability("CONDSTORE") {
            self.session.select_condstore(folder).await?
        } else {
            self.session.select(folder).await?
        };
        if let Some(known) = known {
            let moved = mailbox.uid_next != known.uid_next
                || (mailbox.highest_modseq.is_some()
                    && mailbox.highest_modseq != known.highest_modseq);
            if moved {
                return Ok((self, IdleOutcome::Changed));
            }
        }
        let mut handle = self.session.idle();
        handle.init().await?;
        let response = {
            let (wait, interrupt) = handle.wait_with_timeout(timeout);
            let mut wait = Box::pin(wait);
            tokio::select! {
                response = &mut wait => response?,
                () = wake => {
                    // Soltar el interruptor hace que la espera termine enseguida.
                    drop(interrupt);
                    wait.await?
                }
            }
        };
        let outcome = match response {
            IdleResponse::NewData(_) => IdleOutcome::Changed,
            IdleResponse::Timeout => IdleOutcome::TimedOut,
            IdleResponse::ManualInterrupt => IdleOutcome::Woken,
        };
        let session = handle.done().await?;
        Ok((
            Self {
                session,
                capabilities: self.capabilities,
            },
            outcome,
        ))
    }

    /// Descarga un mensaje entero sin marcarlo como leído, o `None` si ya no
    /// está en la carpeta.
    pub async fn fetch_raw(&mut self, folder: &str, uid: u32) -> Result<Option<Vec<u8>>> {
        self.session.examine(folder).await?;
        let mut stream = self
            .session
            .uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")
            .await?;
        let mut raw = None;
        while let Some(fetch) = stream.try_next().await? {
            if fetch.uid == Some(uid) {
                raw = fetch.body().map(<[u8]>::to_vec);
            }
        }
        Ok(raw)
    }

    /// Guarda un mensaje completo en una carpeta, por ejemplo la copia de un
    /// envío en «Enviados», con las marcas indicadas (`\\Seen`, `\\Draft`…).
    pub async fn append(&mut self, folder: &str, raw: &[u8], flags: &[&str]) -> Result<()> {
        let flags = (!flags.is_empty()).then(|| format!("({})", flags.join(" ")));
        Ok(self
            .session
            .append(folder, flags.as_deref(), None, raw)
            .await?)
    }

    /// Borra del todo los mensajes de una carpeta con ese `Message-ID`.
    ///
    /// En Gmail, borrar en una carpeta solo quita su etiqueta y el mensaje
    /// queda en «Todos». Allí hay que llevarlo a la papelera, `gmail_trash`, y
    /// borrarlo en ella.
    pub async fn delete_by_message_id(
        &mut self,
        folder: &str,
        message_id: &str,
        gmail_trash: Option<&str>,
    ) -> Result<()> {
        let found = self.find_by_message_id(folder, message_id).await?;
        match gmail_trash {
            Some(trash) if trash != folder => {
                self.move_messages(folder, &found, trash).await?;
                // También si no estaba en la carpeta: un intento anterior pudo
                // cortarse después de moverlo.
                let moved = self.find_by_message_id(trash, message_id).await?;
                self.delete_messages(trash, &moved).await
            }
            _ => self.delete_messages(folder, &found).await,
        }
    }

    /// UID de los mensajes de una carpeta con ese `Message-ID`.
    async fn find_by_message_id(&mut self, folder: &str, message_id: &str) -> Result<Vec<u32>> {
        // El identificador puede venir de un mensaje ajeno: no se deja pasar
        // nada que pudiera salirse de las comillas.
        let safe = !message_id.is_empty()
            && message_id
                .chars()
                .all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\\'));
        if !safe {
            return Ok(Vec::new());
        }
        self.session.examine(folder).await?;
        let found = self
            .session
            .uid_search(format!("HEADER Message-ID \"<{message_id}>\""))
            .await?;
        Ok(found.into_iter().collect())
    }

    /// Añade o quita una marca (`\\Seen`, `\\Flagged`...) a varios mensajes.
    pub async fn store_flag(
        &mut self,
        folder: &str,
        uids: &[u32],
        flag: &str,
        add: bool,
    ) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        self.session.select(folder).await?;
        let sign = if add { '+' } else { '-' };
        let query = format!("{sign}FLAGS.SILENT ({flag})");
        let _: Vec<_> = self
            .session
            .uid_store(uid_set(uids), query)
            .await?
            .try_collect()
            .await?;
        Ok(())
    }

    /// Mueve mensajes a otra carpeta. Usa MOVE (RFC 6851) si el servidor lo
    /// ofrece; si no, copia, marca como borrados y expurga.
    pub async fn move_messages(
        &mut self,
        folder: &str,
        uids: &[u32],
        destination: &str,
    ) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        self.session.select(folder).await?;
        if self.has_capability("MOVE") {
            self.session.uid_mv(uid_set(uids), destination).await?;
            return Ok(());
        }
        self.session.uid_copy(uid_set(uids), destination).await?;
        self.expunge_selected(uids).await
    }

    /// Borra mensajes de forma definitiva.
    pub async fn delete_messages(&mut self, folder: &str, uids: &[u32]) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        self.session.select(folder).await?;
        self.expunge_selected(uids).await
    }

    /// Marca como borrados y expurga mensajes de la carpeta ya seleccionada.
    async fn expunge_selected(&mut self, uids: &[u32]) -> Result<()> {
        let set = uid_set(uids);
        let _: Vec<_> = self
            .session
            .uid_store(&set, "+FLAGS.SILENT (\\Deleted)")
            .await?
            .try_collect()
            .await?;
        if self.has_capability("UIDPLUS") {
            // UID EXPUNGE solo toca estos mensajes, no otros que ya estuvieran marcados.
            let _: Vec<_> = self.session.uid_expunge(&set).await?.try_collect().await?;
        } else {
            let _: Vec<_> = self.session.expunge().await?.try_collect().await?;
        }
        Ok(())
    }

    /// Cierra la sesión de forma ordenada.
    pub async fn logout(mut self) -> Result<()> {
        Ok(self.session.logout().await?)
    }
}

/// `Capability` de `async-imap` solo ofrece `Debug`; de ahí se extrae el nombre.
fn normalize_capabilities(debugged: &[String]) -> Vec<String> {
    debugged
        .iter()
        .map(|text| {
            // Formas posibles: `Imap4rev1`, `Auth("PLAIN")`, `Atom("IDLE")`.
            match text.split_once("(\"") {
                Some((kind, rest)) => {
                    let value = rest.trim_end_matches("\")");
                    if kind == "Auth" {
                        format!("AUTH={value}")
                    } else {
                        value.to_owned()
                    }
                }
                None => text.to_uppercase(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xoauth2_response_follows_the_documented_format() {
        assert_eq!(
            xoauth2_response("ana@example.test", "tok"),
            "user=ana@example.test\x01auth=Bearer tok\x01\x01"
        );
    }

    #[test]
    fn a_rejection_keeps_only_what_the_server_said() {
        assert_eq!(
            server_words(
                "no response: code: None, info: Some(\"[AUTHENTICATIONFAILED] Authentication failed.\")"
            ),
            "[AUTHENTICATIONFAILED] Authentication failed."
        );
        assert_eq!(server_words("connection lost"), "connection lost");
    }

    #[test]
    fn credentials_are_not_printed() {
        let auth = Auth::Password {
            user: "ana".into(),
            password: "secreto".into(),
        };
        assert!(!format!("{auth:?}").contains("secreto"));
        let auth = Auth::OAuth2 {
            user: "ana".into(),
            access_token: "secreto".into(),
        };
        assert!(!format!("{auth:?}").contains("secreto"));
    }

    #[test]
    fn roles_come_from_special_use_and_inbox_name() {
        assert_eq!(role_of("inbox", &[]), Some(FolderRole::Inbox));
        assert_eq!(
            role_of("Enviados", &[NameAttribute::Sent]),
            Some(FolderRole::Sent)
        );
        assert_eq!(
            role_of("X", &[NameAttribute::Extension("\\Important".into())]),
            Some(FolderRole::Important)
        );
        assert_eq!(role_of("Proyectos", &[NameAttribute::Marked]), None);
    }

    #[test]
    fn uid_sets_are_compressed_into_ranges() {
        assert_eq!(uid_set(&[]), "");
        assert_eq!(uid_set(&[5]), "5");
        assert_eq!(uid_set(&[1, 2, 3, 7, 9, 10]), "1:3,7,9:10");
    }

    #[test]
    fn capabilities_are_normalized() {
        let caps = normalize_capabilities(&[
            "Imap4rev1".to_owned(),
            "Auth(\"PLAIN\")".to_owned(),
            "Atom(\"CONDSTORE\")".to_owned(),
        ]);
        assert_eq!(caps, ["IMAP4REV1", "AUTH=PLAIN", "CONDSTORE"]);
    }
}
