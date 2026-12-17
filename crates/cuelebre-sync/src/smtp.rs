// SPDX-License-Identifier: GPL-3.0-only

//! Construcción y envío de mensajes.
//!
//! Este módulo es la única parte del motor que conoce `lettre` y
//! `mail-builder` (ADR 0001).

use cuelebre_core::Address;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address as BuilderAddress;
use mail_builder::headers::content_type::ContentType;
use mail_builder::mime::MimePart;

use crate::imap::{Auth, Security};

/// Parámetros de envío de una cuenta.
#[derive(Debug, Clone)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub auth: Auth,
    /// Ver `ImapConfig::accept_invalid_certs`.
    pub accept_invalid_certs: bool,
}

/// Un fichero adjunto a un mensaje saliente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingAttachment {
    pub filename: String,
    pub content_type: String,
    /// Si es una imagen del HTML, con qué nombre (`cid:`) se refiere a ella.
    pub content_id: Option<String>,
    pub data: Vec<u8>,
}

/// Un mensaje listo para enviar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutgoingMessage {
    pub from: Option<Address>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub subject: String,
    pub text: String,
    /// Versión HTML del cuerpo, si la hay. Se envía junto al texto como alternativa.
    pub html: Option<String>,
    /// `Message-ID` del mensaje al que se responde, sin `<` ni `>`.
    pub in_reply_to: Option<String>,
    /// Cadena de `Message-ID` del hilo, del más antiguo al más reciente.
    pub references: Vec<String>,
    pub attachments: Vec<OutgoingAttachment>,
}

/// Resultado de un envío.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentMessage {
    /// El mensaje tal como debe guardarse en «Enviados»: incluye la cabecera
    /// `Bcc`, que los destinatarios no reciben.
    pub raw: Vec<u8>,
    /// `Message-ID` asignado, sin `<` ni `>`.
    pub message_id: String,
}

/// Errores de envío.
#[derive(Debug, thiserror::Error)]
pub enum SmtpError {
    #[error("el mensaje no tiene remitente")]
    MissingSender,
    #[error("el mensaje no tiene destinatarios")]
    NoRecipients,
    #[error("dirección no válida: {0}")]
    InvalidAddress(String),
    #[error("error de TLS: {0}")]
    Tls(String),
    #[error("el servidor rechazó el envío: {0}")]
    Rejected(String),
    #[error("no se pudo enviar: {0}")]
    Transport(String),
    #[error("no se pudo conectar: {0}")]
    Connect(String),
    #[error("no se pudo construir el mensaje: {0}")]
    Build(#[from] std::io::Error),
}

type Result<T> = std::result::Result<T, SmtpError>;

fn builder_address(address: &Address) -> BuilderAddress<'_> {
    BuilderAddress::new_address(address.name.as_deref(), address.email.as_str())
}

fn builder_list(addresses: &[Address]) -> BuilderAddress<'_> {
    BuilderAddress::new_list(addresses.iter().map(builder_address).collect())
}

/// Construye el mensaje RFC 5322. Con `with_bcc` incluye la cabecera `Bcc`.
fn build(message: &OutgoingMessage, message_id: &str, with_bcc: bool) -> Result<Vec<u8>> {
    let from = message.from.as_ref().ok_or(SmtpError::MissingSender)?;
    let mut builder = MessageBuilder::new()
        .message_id(message_id.to_owned())
        .from(builder_address(from))
        .subject(message.subject.as_str());
    if !message.to.is_empty() {
        builder = builder.to(builder_list(&message.to));
    }
    if !message.cc.is_empty() {
        builder = builder.cc(builder_list(&message.cc));
    }
    if with_bcc && !message.bcc.is_empty() {
        builder = builder.bcc(builder_list(&message.bcc));
    }
    if let Some(in_reply_to) = &message.in_reply_to {
        builder = builder.in_reply_to(in_reply_to.clone());
    }
    if !message.references.is_empty() {
        builder = builder.references(message.references.clone());
    }
    Ok(builder.body(body(message)).write_to_vec()?)
}

/// Cuerpo del mensaje: texto y HTML como alternativas, las imágenes del HTML
/// junto a él y, fuera de todo eso, los adjuntos.
fn body(message: &OutgoingMessage) -> MimePart<'_> {
    // Una imagen que el HTML ya no usa no se envía; sin HTML es un adjunto más.
    let used = |id: &str| {
        message
            .html
            .as_ref()
            .is_some_and(|html| html.contains(&format!("cid:{id}")))
    };
    let mut images = Vec::new();
    let mut files = Vec::new();
    for file in &message.attachments {
        let part = MimePart::new(file.content_type.as_str(), file.data.as_slice());
        match &file.content_id {
            Some(id) if used(id) => images.push(
                part.header(
                    "Content-Disposition",
                    ContentType::new("inline").attribute("filename", file.filename.as_str()),
                )
                .cid(id.as_str()),
            ),
            Some(_) if message.html.is_some() => {}
            _ => files.push(part.attachment(file.filename.as_str())),
        }
    }
    let text = MimePart::new("text/plain", message.text.as_str());
    let content = match &message.html {
        None => text,
        Some(html) => {
            let html = MimePart::new("text/html", html.as_str());
            let html = if images.is_empty() {
                html
            } else {
                images.insert(0, html);
                MimePart::new("multipart/related", images)
            };
            MimePart::new("multipart/alternative", vec![text, html])
        }
    };
    if files.is_empty() {
        return content;
    }
    files.insert(0, content);
    MimePart::new("multipart/mixed", files)
}

/// Construye la versión de un borrador que se guarda en el servidor. No hace
/// falta que tenga destinatarios.
pub fn draft(message: &OutgoingMessage, message_id: &str) -> Result<Vec<u8>> {
    build(message, message_id, true)
}

/// Genera un `Message-ID` único con el dominio del remitente.
pub fn new_message_id(from: &Address) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    // El hasher de la biblioteca estándar se siembra al azar en cada proceso.
    let random = {
        use std::hash::{BuildHasher, Hasher};
        std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish()
    };
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    let domain = from
        .email
        .rsplit_once('@')
        .map_or("localhost", |(_, domain)| domain);
    format!("{nanos:x}.{random:x}.{counter:x}@{domain}")
}

fn transport(config: &SmtpConfig) -> Result<AsyncSmtpTransport<Tokio1Executor>> {
    let tls_parameters = || -> Result<TlsParameters> {
        TlsParameters::builder(config.host.clone())
            .dangerous_accept_invalid_certs(config.accept_invalid_certs)
            .dangerous_accept_invalid_hostnames(config.accept_invalid_certs)
            .build_rustls()
            .map_err(|err| SmtpError::Tls(err.to_string()))
    };
    let tls = match config.security {
        Security::Tls => Tls::Wrapper(tls_parameters()?),
        Security::StartTls => Tls::Required(tls_parameters()?),
        Security::None => Tls::None,
    };
    let (credentials, mechanisms) = match &config.auth {
        Auth::Password { user, password } => (
            Credentials::new(user.clone(), password.clone()),
            vec![Mechanism::Plain, Mechanism::Login],
        ),
        Auth::OAuth2 { user, access_token } => (
            Credentials::new(user.clone(), access_token.clone()),
            vec![Mechanism::Xoauth2],
        ),
    };
    Ok(
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(config.host.as_str())
            .port(config.port)
            .tls(tls)
            .credentials(credentials)
            .authentication(mechanisms)
            .build(),
    )
}

fn envelope_address(address: &Address) -> Result<lettre::Address> {
    address
        .email
        .parse()
        .map_err(|_| SmtpError::InvalidAddress(address.email.clone()))
}

/// Entra en el servidor y sale sin enviar nada, para comprobar una cuenta.
pub async fn check(config: &SmtpConfig) -> Result<()> {
    match transport(config)?.test_connection().await {
        Ok(true) => Ok(()),
        Ok(false) => Err(SmtpError::Connect("el servidor no responde".into())),
        Err(err) if err.is_permanent() || err.is_transient() => {
            Err(SmtpError::Rejected(err.to_string()))
        }
        Err(err) => Err(SmtpError::Connect(err.to_string())),
    }
}

/// Envía un mensaje y devuelve la copia que debe guardarse en «Enviados».
pub async fn send(config: &SmtpConfig, message: &OutgoingMessage) -> Result<SentMessage> {
    let from = message.from.as_ref().ok_or(SmtpError::MissingSender)?;
    let recipients = message
        .to
        .iter()
        .chain(&message.cc)
        .chain(&message.bcc)
        .map(envelope_address)
        .collect::<Result<Vec<_>>>()?;
    if recipients.is_empty() {
        return Err(SmtpError::NoRecipients);
    }
    let envelope = lettre::address::Envelope::new(Some(envelope_address(from)?), recipients)
        .map_err(|err| SmtpError::InvalidAddress(err.to_string()))?;

    let message_id = new_message_id(from);
    let wire = build(message, &message_id, false)?;
    transport(config)?
        .send_raw(&envelope, &wire)
        .await
        .map_err(|err| {
            if err.is_permanent() || err.is_transient() {
                SmtpError::Rejected(err.to_string())
            } else {
                SmtpError::Transport(err.to_string())
            }
        })?;
    Ok(SentMessage {
        raw: build(message, &message_id, true)?,
        message_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuelebre_core::mime;

    fn address(name: &str, email: &str) -> Address {
        Address {
            name: (!name.is_empty()).then(|| name.to_owned()),
            email: email.to_owned(),
        }
    }

    fn sample() -> OutgoingMessage {
        OutgoingMessage {
            from: Some(address("Ana Prieto", "ana@cuelebre.test")),
            to: vec![address("José Muñoz", "jose@cuelebre.test")],
            cc: vec![address("", "bea@cuelebre.test")],
            bcc: vec![address("", "oculto@cuelebre.test")],
            subject: "Re: Felicitación de cumpleaños".into(),
            text: "¡Gracias, José!\n.una línea que empieza por punto".into(),
            html: Some("<p>¡Gracias, <b>José</b>!</p>".into()),
            in_reply_to: Some("latin1-008@cuelebre.test".into()),
            references: vec![
                "raiz@cuelebre.test".into(),
                "latin1-008@cuelebre.test".into(),
            ],
            attachments: vec![OutgoingAttachment {
                filename: "nota año.txt".into(),
                content_type: "text/plain".into(),
                content_id: None,
                data: b"contenido".to_vec(),
            }],
        }
    }

    #[test]
    fn built_message_round_trips_through_the_parser() {
        let raw = build(&sample(), "id-1@cuelebre.test", true).unwrap();
        let parsed = mime::parse("cuenta", &raw).unwrap();
        assert_eq!(parsed.message_id.as_deref(), Some("id-1@cuelebre.test"));
        assert_eq!(parsed.subject, "Re: Felicitación de cumpleaños");
        assert_eq!(parsed.from, [address("Ana Prieto", "ana@cuelebre.test")]);
        assert_eq!(parsed.to, [address("José Muñoz", "jose@cuelebre.test")]);
        assert_eq!(parsed.cc, [address("", "bea@cuelebre.test")]);
        assert_eq!(parsed.bcc, [address("", "oculto@cuelebre.test")]);
        assert_eq!(parsed.in_reply_to, ["latin1-008@cuelebre.test"]);
        assert_eq!(
            parsed.references,
            ["raiz@cuelebre.test", "latin1-008@cuelebre.test"]
        );
        assert!(parsed.text.unwrap().contains("¡Gracias, José!"));
        assert!(parsed.html.unwrap().contains("<b>José</b>"));
        assert!(parsed.date.is_some());
        assert_eq!(parsed.attachments.len(), 1);
        assert_eq!(
            parsed.attachments[0].filename.as_deref(),
            Some("nota año.txt")
        );
        assert_eq!(parsed.attachments[0].size, 9);
    }

    #[test]
    fn images_of_the_text_travel_inside_it() {
        let image = |id: &str| OutgoingAttachment {
            filename: "foto año.png".into(),
            content_type: "image/png".into(),
            content_id: Some(id.into()),
            data: vec![1, 2, 3],
        };
        let mut message = sample();
        message.html = Some("<p>Mira: <img src=\"cid:usada@x\"></p>".into());
        message.attachments.push(image("usada@x"));
        message.attachments.push(image("borrada@x"));
        let raw = build(&message, "id-3@cuelebre.test", true).unwrap();
        let parsed = mime::parse("cuenta", &raw).unwrap();
        let found: Vec<_> = parsed
            .attachments
            .iter()
            .map(|a| (a.filename.as_deref(), a.content_id.as_deref(), a.inline))
            .collect();
        assert_eq!(
            found,
            [
                (Some("foto año.png"), Some("usada@x"), true),
                (Some("nota año.txt"), None, false)
            ]
        );
        assert!(parsed.text.unwrap().contains("¡Gracias, José!"));
        let wire = String::from_utf8_lossy(&raw);
        let order = [
            "multipart/mixed",
            "multipart/alternative",
            "multipart/related",
        ]
        .map(|kind| wire.find(kind).unwrap());
        assert!(order.is_sorted());

        // Sin HTML no hay texto que la enseñe, pero tampoco se pierde.
        message.html = None;
        let raw = build(&message, "id-4@cuelebre.test", true).unwrap();
        assert_eq!(mime::parse("cuenta", &raw).unwrap().attachments.len(), 3);
    }

    #[test]
    fn bcc_is_left_out_of_what_recipients_receive() {
        let wire = build(&sample(), "id-2@cuelebre.test", false).unwrap();
        assert!(!String::from_utf8_lossy(&wire).contains("oculto@cuelebre.test"));
        assert!(mime::parse("cuenta", &wire).unwrap().bcc.is_empty());
    }

    #[test]
    fn message_ids_are_unique_and_use_the_sender_domain() {
        let from = address("", "ana@cuelebre.test");
        let (first, second) = (new_message_id(&from), new_message_id(&from));
        assert_ne!(first, second);
        assert!(first.ends_with("@cuelebre.test"));
    }

    #[test]
    fn sender_and_recipients_are_required() {
        let config = SmtpConfig {
            host: "127.0.0.1".into(),
            port: 1,
            security: Security::None,
            auth: Auth::Password {
                user: String::new(),
                password: String::new(),
            },
            accept_invalid_certs: false,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let no_sender = OutgoingMessage {
            from: None,
            ..sample()
        };
        assert!(matches!(
            runtime.block_on(send(&config, &no_sender)),
            Err(SmtpError::MissingSender)
        ));
        let nobody = OutgoingMessage {
            to: vec![],
            cc: vec![],
            bcc: vec![],
            ..sample()
        };
        assert!(matches!(
            runtime.block_on(send(&config, &nobody)),
            Err(SmtpError::NoRecipients)
        ));
        let bad = OutgoingMessage {
            to: vec![address("", "sin-arroba")],
            ..sample()
        };
        assert!(matches!(
            runtime.block_on(send(&config, &bad)),
            Err(SmtpError::InvalidAddress(_))
        ));
    }
}
