// SPDX-License-Identifier: GPL-3.0-only

//! Lectura de mensajes RFC 5322/MIME hacia el modelo de Cuelebre.

use mail_parser::MessageParser;
use sha2::{Digest, Sha256};

use crate::model::Address;

/// Longitud máxima del extracto que se muestra en la lista de hilos.
const SNIPPET_CHARS: usize = 200;

/// Un adjunto o parte incrustada de un mensaje.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentInfo {
    /// Posición de la parte dentro del mensaje, para descargarla después.
    pub part_index: u32,
    pub filename: Option<String>,
    pub content_type: String,
    /// Tamaño ya descodificado, en bytes.
    pub size: u64,
    pub content_id: Option<String>,
    /// Verdadero si la parte se muestra dentro del cuerpo (`cid:`).
    pub inline: bool,
}

/// Un mensaje ya interpretado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMessage {
    /// Identificador estable: no cambia si el mensaje se mueve de carpeta.
    pub stable_id: String,
    /// `Message-ID` sin los signos `<` y `>`.
    pub message_id: Option<String>,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
    pub subject: String,
    /// Segundos desde 1970 (UTC), según la cabecera `Date`.
    pub date: Option<i64>,
    pub from: Vec<Address>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub reply_to: Vec<Address>,
    /// Cuerpo en texto plano. Si el mensaje solo trae HTML, se deriva de él.
    pub text: Option<String>,
    /// Cuerpo HTML tal como llegó, sin sanear. `None` si el mensaje no trae HTML.
    pub html: Option<String>,
    pub snippet: String,
    pub attachments: Vec<AttachmentInfo>,
    /// Verdadero si viene de una lista de correo (`List-Id` o `List-Unsubscribe`).
    pub is_list: bool,
}

fn addresses(list: Option<mail_parser::AddressList<'_>>) -> Vec<Address> {
    let Some(list) = list else { return Vec::new() };
    list.mailboxes()
        .map(|mailbox| Address {
            name: mailbox
                .name()
                .map(|name| name.trim().to_owned())
                .filter(|n| !n.is_empty()),
            email: mailbox.address().unwrap_or_default().trim().to_lowercase(),
        })
        .filter(|address| address.name.is_some() || !address.email.is_empty())
        .collect()
}

fn text_list(list: Option<mail_parser::TextList<'_>>) -> Vec<String> {
    let Some(list) = list else { return Vec::new() };
    (0..list.len())
        .filter_map(|index| list.get(index))
        .map(str::to_owned)
        .collect()
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Extracto del cuerpo: sin líneas citadas y con los espacios colapsados.
fn snippet(text: &str) -> String {
    let unquoted: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('>'))
        .collect();
    collapse_whitespace(&unquoted.join(" "))
        .chars()
        .take(SNIPPET_CHARS)
        .collect()
}

/// Identificador estable de un mensaje.
///
/// Sigue la idea de Mailspring: se calcula a partir de las cabeceras, de modo
/// que el mismo mensaje conserva su identificador al cambiar de carpeta o de
/// UID. La cuenta forma parte del cálculo para que dos cuentas que reciben el
/// mismo mensaje no colisionen.
fn stable_id(account_id: &str, parsed: &ParsedMessage) -> String {
    let mut hasher = Sha256::new();
    let mut field = |value: &str| {
        hasher.update((value.len() as u64).to_le_bytes());
        hasher.update(value.as_bytes());
    };
    field(account_id);
    match &parsed.message_id {
        // Con Message-ID basta: es único por definición.
        Some(message_id) => field(message_id),
        // Sin él, se combinan las cabeceras que identifican el mensaje.
        None => {
            field("");
            field(&parsed.date.unwrap_or_default().to_string());
            field(&parsed.subject);
            for list in [&parsed.from, &parsed.to, &parsed.cc, &parsed.bcc] {
                let emails: Vec<&str> = list.iter().map(|a| a.email.as_str()).collect();
                field(&emails.join(","));
            }
        }
    }
    let digest = hasher.finalize();
    digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Interpreta un mensaje completo o solo sus cabeceras.
///
/// Es tolerante: un mensaje mal formado produce un resultado con los campos
/// que se hayan podido leer. Devuelve `None` solo si `raw` está vacío o no
/// contiene nada parecido a un mensaje.
pub fn parse(account_id: &str, raw: &[u8]) -> Option<ParsedMessage> {
    let message = MessageParser::default().parse(raw)?;

    let html = message
        .html_body()
        .any(|part| part.is_content_type("text", "html"))
        .then(|| message.body_html(0).map(|html| html.into_owned()))
        .flatten();
    let text = message
        .body_text(0)
        .map(|text| text.into_owned())
        .filter(|t| !t.trim().is_empty());

    let attachments = message
        .attachments()
        .map(|part| {
            let content_type = part
                .content_type()
                .map(|ct| match ct.subtype() {
                    Some(subtype) => format!("{}/{}", ct.ctype(), subtype).to_lowercase(),
                    None => ct.ctype().to_lowercase(),
                })
                .unwrap_or_else(|| "application/octet-stream".to_owned());
            AttachmentInfo {
                part_index: part.id(),
                filename: part.attachment_name().map(str::to_owned),
                content_type,
                size: part.decoded_len() as u64,
                content_id: part.content_id().map(str::to_owned),
                inline: part.is_inline() || part.content_id().is_some(),
            }
        })
        .collect();

    let mut parsed = ParsedMessage {
        stable_id: String::new(),
        message_id: message.message_id().map(str::to_owned),
        in_reply_to: text_list(message.in_reply_to()),
        references: text_list(message.references()),
        subject: collapse_whitespace(message.subject().unwrap_or_default()),
        date: message.date().map(|date| date.to_timestamp()),
        from: addresses(message.from()),
        to: addresses(message.to()),
        cc: addresses(message.cc()),
        bcc: addresses(message.bcc()),
        reply_to: addresses(message.reply_to()),
        snippet: text.as_deref().map(snippet).unwrap_or_default(),
        text,
        html,
        attachments,
        is_list: message.list_id().is_some() || message.list_unsubscribe().is_some(),
    };
    parsed.stable_id = stable_id(account_id, &parsed);
    Some(parsed)
}

/// Contenido ya descodificado de cada adjunto de un mensaje, con la posición
/// que figura en [`AttachmentInfo::part_index`].
pub fn attachment_contents(raw: &[u8]) -> Vec<(u32, Vec<u8>)> {
    MessageParser::default()
        .parse(raw)
        .map(|message| {
            message
                .attachments()
                .map(|part| (part.id(), part.decoded().into_owned()))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_contents_match_their_description() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../dev/mail/fixtures/03-adjunto.eml");
        let raw = std::fs::read(path).unwrap();
        let described: Vec<_> = parse("cuenta", &raw)
            .unwrap()
            .attachments
            .into_iter()
            .map(|a| (a.part_index, a.size))
            .collect();
        let contents: Vec<_> = attachment_contents(&raw)
            .into_iter()
            .map(|(index, data)| (index, data.len() as u64))
            .collect();
        assert!(!contents.is_empty());
        assert_eq!(contents, described);
    }

    fn fixture(name: &str) -> ParsedMessage {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../dev/mail/fixtures")
            .join(name);
        parse("cuenta", &std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn plain_text_message() {
        let m = fixture("01-texto-plano.eml");
        assert_eq!(m.subject, "Reunion del jueves");
        assert_eq!(m.message_id.as_deref(), Some("plano-001@cuelebre.test"));
        assert_eq!(m.date, Some(1_793_607_300));
        assert_eq!(m.from[0].name.as_deref(), Some("Bea Castro"));
        assert_eq!(m.from[0].email, "bea@cuelebre.test");
        assert!(m.html.is_none());
        assert!(m.snippet.starts_with("Hola Ana: Te confirmo"));
        assert!(m.attachments.is_empty());
    }

    #[test]
    fn encoded_headers_and_html_alternative() {
        let m = fixture("02-html-alternativa.eml");
        assert_eq!(m.subject, "Presentación de otoño — versión final");
        assert_eq!(m.from[0].name.as_deref(), Some("Carlos Noriega Méndez"));
        assert_eq!(m.cc.len(), 1);
        assert!(m.text.unwrap().contains("¿Puedes revisarla mañana?"));
        assert!(
            m.html
                .unwrap()
                .contains("<strong>presentación de otoño</strong>")
        );
    }

    #[test]
    fn attachments_with_rfc2231_filename() {
        let m = fixture("03-adjunto.eml");
        let names: Vec<_> = m
            .attachments
            .iter()
            .map(|a| a.filename.as_deref())
            .collect();
        assert_eq!(names, [Some("datos.csv"), Some("informe año 2026.txt")]);
        assert_eq!(m.attachments[0].content_type, "text/csv");
        assert_eq!(m.attachments[0].size, 44);
        assert!(!m.attachments[0].inline);
    }

    #[test]
    fn thread_references_and_quote_free_snippet() {
        let m = fixture("06-hilo-3.eml");
        assert_eq!(m.in_reply_to, ["hilo-b@cuelebre.test"]);
        assert_eq!(
            m.references,
            ["hilo-a@cuelebre.test", "hilo-b@cuelebre.test"]
        );
        assert_eq!(m.snippet, "Yo prefiero el 22, el 20 estoy fuera.");
    }

    #[test]
    fn inline_image_and_text_derived_from_html() {
        let m = fixture("07-imagen-inline.eml");
        assert_eq!(m.attachments.len(), 1);
        assert!(m.attachments[0].inline);
        assert_eq!(
            m.attachments[0].content_id.as_deref(),
            Some("logo@cuelebre.test")
        );
        assert!(m.text.unwrap().contains("Mira el logo"));
        // El HTML se guarda tal cual: sanearlo es tarea de la vista.
        assert!(m.html.unwrap().contains("<script>"));
    }

    #[test]
    fn latin1_message() {
        let m = fixture("08-latin1.eml");
        assert_eq!(m.subject, "Felicitación de cumpleaños");
        assert_eq!(m.from[0].name.as_deref(), Some("José Muñoz"));
        assert!(m.text.unwrap().starts_with("¡Feliz cumpleaños, Ana!"));
    }

    #[test]
    fn malformed_message_is_still_readable() {
        let m = fixture("09-malformado.eml");
        assert_eq!(
            m.subject,
            "asunto con espacios y sin fecha ni identificador"
        );
        assert_eq!(m.date, None);
        assert_eq!(m.message_id, None);
        assert_eq!(m.from[0].name.as_deref(), Some("remitente sin formato"));
        assert_eq!(m.from[0].email, "");
        assert!(m.text.unwrap().contains("no tiene Date ni Message-ID"));
        assert_eq!(m.stable_id.len(), 32);
    }

    #[test]
    fn mailing_list_is_detected() {
        assert!(fixture("10-lista.eml").is_list);
        assert!(!fixture("01-texto-plano.eml").is_list);
    }

    #[test]
    fn stable_id_depends_on_account_and_message_only() {
        let raw = b"Message-ID: <a@b>\r\nSubject: uno\r\n\r\nhola\r\n";
        let same = b"Subject: uno\r\nMessage-ID: <a@b>\r\nX-Otra: 1\r\n\r\nhola\r\n";
        let other = b"Message-ID: <c@d>\r\nSubject: uno\r\n\r\nhola\r\n";
        let id = parse("cuenta", raw).unwrap().stable_id;
        assert_eq!(id, parse("cuenta", same).unwrap().stable_id);
        assert_ne!(id, parse("cuenta", other).unwrap().stable_id);
        assert_ne!(id, parse("otra", raw).unwrap().stable_id);
    }

    #[test]
    fn empty_input_is_rejected() {
        assert!(parse("cuenta", b"").is_none());
    }
}
