// SPDX-License-Identifier: GPL-3.0-only

//! Averigua los servidores de una cuenta a partir de su dirección, y comprueba
//! que se puede entrar en ellos antes de guardarla.
//!
//! Por orden: proveedores conocidos (sin salir del equipo), la base pública de
//! Thunderbird (a la que solo se manda el dominio, nunca la dirección) y, si
//! no hay suerte, los nombres más habituales para que el usuario los corrija.

use std::time::Duration;

use serde::Serialize;

use crate::account::{AccountSettings, Server};
use crate::imap::{Auth, ImapError, ImapSession, Security};
use crate::smtp::{self, SmtpError};

const DIRECTORY: &str = "https://autoconfig.thunderbird.net/v1.1/";
const TIMEOUT: Duration = Duration::from_secs(8);
/// Un fichero de configuración es pequeño; lo que pase de aquí no lo es.
const MAX_ANSWER: usize = 256 * 1024;

/// De dónde salen los servidores propuestos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Proveedor que Cuelebre conoce.
    Known,
    /// Base pública de Thunderbird.
    Directory,
    /// Nombres habituales, sin comprobar.
    Guess,
}

/// Algo que conviene decir al usuario sobre su proveedor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Advice {
    /// Pide una contraseña de aplicación en lugar de la de la cuenta.
    AppPassword,
    /// Solo deja entrar con su propio inicio de sesión, que aún no hay.
    OwnLogin,
    /// Es Gmail: mejor con el inicio de sesión de Google.
    Gmail,
}

/// Servidores propuestos para una dirección.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Discovery {
    pub imap: Server,
    pub smtp: Server,
    /// Nombre con el que se entra; casi siempre, la dirección.
    pub username: String,
    pub source: Source,
    pub advice: Option<Advice>,
}

fn server(host: &str, port: u16, security: Security) -> Server {
    Server {
        host: host.to_owned(),
        port,
        security,
    }
}

/// Parte de una dirección tras la arroba, en minúsculas. `None` si no es una
/// dirección o el dominio tiene algo que no puede ir en un nombre de servidor.
pub fn domain_of(email: &str) -> Option<String> {
    let (local, domain) = email.trim().rsplit_once('@')?;
    let domain = domain.to_ascii_lowercase();
    (!local.is_empty() && is_host(&domain) && domain.contains('.')).then_some(domain)
}

/// Verdadero si es un nombre de servidor corriente. Sirve también para no
/// fiarse de lo que diga un fichero de configuración ajeno.
pub fn is_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host
            .split('.')
            .all(|label| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-'))
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
}

fn known(domain: &str, email: &str) -> Option<Discovery> {
    let found = |imap: Server, smtp: Server, advice| Discovery {
        imap,
        smtp,
        username: email.to_owned(),
        source: Source::Known,
        advice: Some(advice),
    };
    Some(match domain {
        "gmail.com" | "googlemail.com" => found(
            server("imap.gmail.com", 993, Security::Tls),
            server("smtp.gmail.com", 465, Security::Tls),
            Advice::Gmail,
        ),
        "icloud.com" | "me.com" | "mac.com" => found(
            server("imap.mail.me.com", 993, Security::Tls),
            server("smtp.mail.me.com", 587, Security::StartTls),
            Advice::AppPassword,
        ),
        "yahoo.com" | "yahoo.es" | "ymail.com" => found(
            server("imap.mail.yahoo.com", 993, Security::Tls),
            server("smtp.mail.yahoo.com", 465, Security::Tls),
            Advice::AppPassword,
        ),
        "fastmail.com" | "fastmail.fm" => found(
            server("imap.fastmail.com", 993, Security::Tls),
            server("smtp.fastmail.com", 465, Security::Tls),
            Advice::AppPassword,
        ),
        "outlook.com" | "outlook.es" | "hotmail.com" | "hotmail.es" | "live.com" | "msn.com" => {
            found(
                server("outlook.office365.com", 993, Security::Tls),
                server("smtp-mail.outlook.com", 587, Security::StartTls),
                Advice::OwnLogin,
            )
        }
        _ => return None,
    })
}

fn guess(domain: &str, email: &str) -> Discovery {
    Discovery {
        imap: server(&format!("imap.{domain}"), 993, Security::Tls),
        smtp: server(&format!("smtp.{domain}"), 465, Security::Tls),
        username: email.to_owned(),
        source: Source::Guess,
        advice: None,
    }
}

/// Texto de la primera etiqueta `<name>` dentro de `xml`.
fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&format!("</{name}>"))? + start;
    Some(xml[start..end].trim())
}

/// Primer bloque `<kind type="protocol">…</kind>`.
fn block<'a>(xml: &'a str, kind: &str, protocol: &str) -> Option<&'a str> {
    let open = format!("<{kind} type=\"{protocol}\"");
    let start = xml.find(&open)?;
    let end = xml[start..].find(&format!("</{kind}>"))? + start;
    Some(&xml[start..end])
}

/// Un servidor de un fichero de Thunderbird, y si admite entrar con contraseña.
/// Nunca se acepta uno sin cifrar ni con un nombre raro.
fn directory_server(block: &str) -> Option<(Server, bool)> {
    let host = tag(block, "hostname")?.to_ascii_lowercase();
    let port: u16 = tag(block, "port")?.parse().ok().filter(|port| *port != 0)?;
    let security = match tag(block, "socketType")? {
        "SSL" => Security::Tls,
        "STARTTLS" => Security::StartTls,
        _ => return None,
    };
    let with_password = block
        .split("<authentication>")
        .skip(1)
        .filter_map(|rest| rest.split("</authentication>").next())
        .any(|method| matches!(method.trim(), "password-cleartext" | "plain"));
    is_host(&host).then(|| (server(&host, port, security), with_password))
}

/// Lee un fichero de configuración de Thunderbird. Es contenido ajeno: solo se
/// toman nombres de servidor, puertos y la forma del nombre de usuario.
pub fn parse_directory(xml: &str, email: &str) -> Option<Discovery> {
    let incoming = block(xml, "incomingServer", "imap")?;
    let (imap, imap_password) = directory_server(incoming)?;
    let (smtp, smtp_password) = directory_server(block(xml, "outgoingServer", "smtp")?)?;
    let local = email.split('@').next().unwrap_or(email);
    let username = match tag(incoming, "username") {
        Some("%EMAILLOCALPART%") => local.to_owned(),
        _ => email.to_owned(),
    };
    Some(Discovery {
        imap,
        smtp,
        username,
        source: Source::Directory,
        advice: (!(imap_password && smtp_password)).then_some(Advice::OwnLogin),
    })
}

async fn ask_directory(domain: &str, email: &str) -> Option<Discovery> {
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let mut answer = client
        .get(format!("{DIRECTORY}{domain}"))
        .send()
        .await
        .ok()?;
    if !answer.status().is_success() {
        return None;
    }
    // El tamaño no siempre viene anunciado: se lee a trozos y con tope.
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_ANSWER {
            return None;
        }
    }
    parse_directory(std::str::from_utf8(&body).ok()?, email)
}

/// Propone servidores para una dirección. `None` si no es una dirección.
/// Con `online`, pregunta a la base de Thunderbird por el dominio.
pub async fn discover(email: &str, online: bool) -> Option<Discovery> {
    let email = email.trim();
    let domain = domain_of(email)?;
    if let Some(found) = known(&domain, email) {
        return Some(found);
    }
    if online && let Some(found) = ask_directory(&domain, email).await {
        return Some(found);
    }
    Some(guess(&domain, email))
}

/// Qué servidor no ha dejado entrar.
#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error("el servidor de entrada no ha dejado entrar: {0}")]
    Incoming(#[source] ImapError),
    #[error("el servidor de salida no ha dejado entrar: {0}")]
    Outgoing(#[source] SmtpError),
}

/// Entra en los dos servidores de una cuenta sin cambiar nada en ellos.
pub async fn check(settings: &AccountSettings, auth: Auth) -> Result<(), CheckError> {
    let incoming = async {
        let session = ImapSession::connect(&settings.imap_config(auth.clone())).await?;
        let _ = session.logout().await;
        Ok(())
    };
    let smtp_config = settings.smtp_config(auth.clone());
    let (incoming, outgoing): (Result<(), ImapError>, _) =
        tokio::join!(incoming, smtp::check(&smtp_config));
    incoming.map_err(CheckError::Incoming)?;
    outgoing.map_err(CheckError::Outgoing)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"<?xml version="1.0"?>
<clientConfig version="1.1">
  <emailProvider id="ejemplo.example">
    <domain>ejemplo.example</domain>
    <incomingServer type="pop3"><hostname>pop.ejemplo.example</hostname><port>995</port>
      <socketType>SSL</socketType></incomingServer>
    <incomingServer type="imap">
      <hostname>IMAP.ejemplo.example</hostname>
      <port>993</port>
      <socketType>SSL</socketType>
      <username>%EMAILLOCALPART%</username>
      <authentication>OAuth2</authentication>
      <authentication>password-cleartext</authentication>
    </incomingServer>
    <outgoingServer type="smtp">
      <hostname>smtp.ejemplo.example</hostname>
      <port>587</port>
      <socketType>STARTTLS</socketType>
      <username>%EMAILADDRESS%</username>
      <authentication>password-cleartext</authentication>
    </outgoingServer>
  </emailProvider>
</clientConfig>"#;

    #[test]
    fn thunderbird_files_are_read() {
        let found = parse_directory(FILE, "ana@ejemplo.example").unwrap();
        assert_eq!(
            found.imap,
            server("imap.ejemplo.example", 993, Security::Tls)
        );
        assert_eq!(
            found.smtp,
            server("smtp.ejemplo.example", 587, Security::StartTls)
        );
        assert_eq!((found.username.as_str(), found.advice), ("ana", None));
        let oauth_only = FILE.replace("<authentication>password-cleartext</authentication>", "");
        assert_eq!(
            parse_directory(&oauth_only, "ana@ejemplo.example")
                .unwrap()
                .advice,
            Some(Advice::OwnLogin)
        );
    }

    #[test]
    fn odd_files_are_not_trusted() {
        for (from, to) in [
            (
                "<socketType>SSL</socketType>",
                "<socketType>plain</socketType>",
            ),
            ("IMAP.ejemplo.example", "imap.ejemplo.example/../x"),
            ("IMAP.ejemplo.example", "imap ejemplo"),
            ("IMAP.ejemplo.example", "usuario:clave@malo.example"),
            ("<port>993</port>", "<port>99999</port>"),
            ("<port>993</port>", "<port>0</port>"),
            ("type=\"imap\"", "type=\"jmap\""),
        ] {
            assert!(FILE.contains(from));
            let file = FILE.replace(from, to);
            assert_eq!(parse_directory(&file, "ana@ejemplo.example"), None, "{to}");
        }
        assert_eq!(parse_directory("", "a@b.example"), None);
        assert_eq!(
            parse_directory("<incomingServer type=\"imap\"", "a@b.example"),
            None
        );
    }

    /// Sale a internet: `cargo test -p cuelebre-sync -- --ignored directory`.
    #[tokio::test]
    #[ignore = "pregunta a la base pública de Thunderbird"]
    async fn the_public_directory_answers_as_expected() {
        let found = discover("alguien@posteo.de", true).await.unwrap();
        assert_eq!(found.source, Source::Directory, "{found:?}");
        assert!(found.imap.host.ends_with("posteo.de") && found.smtp.host.ends_with("posteo.de"));
        assert_ne!(found.imap.security, Security::None);
        // Un dominio que no conoce nadie acaba en los nombres habituales.
        let found = discover("alguien@no-existe.example", true).await.unwrap();
        assert_eq!(found.source, Source::Guess);
    }

    #[tokio::test]
    async fn addresses_give_servers_without_asking_anyone() {
        let found = discover(" ana@icloud.com ", false).await.unwrap();
        assert_eq!(
            (found.imap.host.as_str(), found.source, found.advice),
            ("imap.mail.me.com", Source::Known, Some(Advice::AppPassword))
        );
        let found = discover("ana@Gmail.com", false).await.unwrap();
        assert_eq!(found.advice, Some(Advice::Gmail));
        let found = discover("ana@estudio.example", false).await.unwrap();
        assert_eq!(
            (
                found.imap.host.as_str(),
                found.smtp.host.as_str(),
                found.source
            ),
            (
                "imap.estudio.example",
                "smtp.estudio.example",
                Source::Guess
            )
        );
        for wrong in [
            "",
            "ana",
            "@x.example",
            "ana@",
            "ana@x",
            "ana@x.example/y",
            "ana@-x.example",
            "ana@x..example",
        ] {
            assert_eq!(discover(wrong, false).await, None, "{wrong}");
        }
    }
}
