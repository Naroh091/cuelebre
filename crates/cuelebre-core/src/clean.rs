// SPDX-License-Identifier: GPL-3.0-only

//! Deja el texto de un correo en lo que su autor escribió de verdad: sin
//! etiquetas, sin lo citado de mensajes anteriores, sin firma y sin avisos
//! legales. Lo usan la IA y la búsqueda por significado, donde todo eso es
//! ruido que además se repite de un mensaje a otro.

/// Quita las etiquetas de un HTML y deja su texto. Es deliberadamente tosco:
/// solo se usa cuando un mensaje no trae versión en texto.
pub fn strip_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let after = &rest[open..];
        let lower: String = after
            .chars()
            .take(12)
            .collect::<String>()
            .to_ascii_lowercase();
        // El contenido de estas etiquetas no es texto que leer.
        let skipped = ["script", "style", "head", "title"]
            .iter()
            .find(|tag| lower[1..].starts_with(**tag));
        if let Some(tag) = skipped {
            let close = format!("</{tag}");
            // En minúsculas ASCII, para que las posiciones sigan valiendo.
            match after.to_ascii_lowercase().find(&close) {
                Some(at) => {
                    rest = &after[at..];
                    rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
                }
                None => rest = "",
            }
            continue;
        }
        let Some(end) = after.find('>') else {
            rest = "";
            break;
        };
        let tag = lower.trim_start_matches(['<', '/']);
        if [
            "br",
            "p",
            "div",
            "tr",
            "li",
            "h1",
            "h2",
            "h3",
            "h4",
            "blockquote",
            "table",
        ]
        .iter()
        .any(|block| {
            tag.strip_prefix(block)
                .is_some_and(|next| !next.starts_with(|c: char| c.is_alphanumeric()))
        }) {
            out.push('\n');
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// El texto legible de un mensaje: su versión en texto o, si falta, la del HTML.
pub fn readable(text: Option<&str>, html: Option<&str>) -> String {
    match (text, html) {
        (Some(text), _) if !text.trim().is_empty() => text.to_owned(),
        (_, Some(html)) => strip_html(html),
        _ => String::new(),
    }
}

/// Si la línea presenta un mensaje citado: «El lunes… escribió:», «On… wrote:».
fn introduces_quote(line: &str) -> bool {
    let line = line.trim();
    let lower = line.to_lowercase();
    if lower.starts_with("-----")
        && (lower.contains("original")
            || lower.contains("reenviado")
            || lower.contains("forwarded"))
    {
        return true;
    }
    if line.len() > 300 || !line.ends_with(':') {
        return false;
    }
    [
        "escribió:",
        "wrote:",
        "a écrit :",
        "a écrit:",
        "schrieb:",
        "escreveu:",
        "ha scritto:",
    ]
    .iter()
    .any(|end| lower.ends_with(end))
}

/// Si la línea abre el bloque de cabeceras que algunos programas ponen antes
/// de lo citado: «De: … Enviado: …».
fn starts_header_block(lines: &[&str], at: usize) -> bool {
    let is = |line: &str, names: &[&str]| {
        let lower = line.trim().to_lowercase();
        names.iter().any(|name| lower.starts_with(name))
    };
    is(lines[at], &["de:", "from:", "von:"])
        && lines[at + 1..].iter().take(4).any(|line| {
            is(
                line,
                &[
                    "enviado:",
                    "sent:",
                    "fecha:",
                    "date:",
                    "gesendet:",
                    "enviado el:",
                ],
            )
        })
}

/// Si la línea es una despedida automática o el separador de una firma.
fn starts_signature(line: &str) -> bool {
    let trimmed = line.trim_end();
    if trimmed == "--" || trimmed == "—" || trimmed == "__" {
        return true;
    }
    let lower = trimmed.trim().to_lowercase();
    [
        "enviado desde mi",
        "sent from my",
        "enviado desde outlook",
        "get outlook for",
        "obtener outlook para",
    ]
    .iter()
    .any(|start| lower.starts_with(start))
}

/// Si un párrafo es un aviso legal de los que se añaden al pie.
fn is_legal_notice(paragraph: &str) -> bool {
    let lower = paragraph.to_lowercase();
    let hits = [
        "confidencial",
        "confidential",
        "destinatario",
        "intended recipient",
        "protección de datos",
        "reglamento (ue)",
        "rgpd",
        "gdpr",
        "lopd",
        "prohibida su",
        "strictly prohibited",
        "antes de imprimir",
        "before printing",
        "responsable del tratamiento",
        "derechos de acceso",
        "this e-mail and any",
        "este mensaje y sus",
        "este correo y sus",
        "privileged",
    ]
    .iter()
    .filter(|needle| lower.contains(**needle))
    .count();
    hits >= 2 || (hits == 1 && paragraph.chars().count() > 280)
}

/// Lo que el autor escribió: sin citas, firma ni avisos legales.
pub fn own_words(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut kept: Vec<&str> = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if introduces_quote(line) || starts_signature(line) || starts_header_block(&lines, at) {
            break;
        }
        if line.trim_start().starts_with('>') {
            continue;
        }
        kept.push(line);
    }
    let joined = kept.join("\n");
    let mut paragraphs: Vec<String> = joined
        .split("\n\n")
        .map(|paragraph| {
            paragraph
                .lines()
                .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|paragraph| !paragraph.is_empty())
        .collect();
    // Los avisos legales van al pie: se quitan desde el final hacia arriba.
    while paragraphs.last().is_some_and(|last| is_legal_notice(last)) {
        paragraphs.pop();
    }
    paragraphs.join("\n\n")
}

/// Fecha y hora en UTC, como `2026-03-02 10:00`.
pub fn date_time(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let seconds = unix.rem_euclid(86_400);
    // Algoritmo de Howard Hinnant para pasar de días a fecha civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        seconds / 3600,
        seconds % 3600 / 60
    )
}

/// Corta un texto por caracteres sin partir ninguno.
pub fn truncate(text: &str, max_chars: usize) -> &str {
    match text.char_indices().nth(max_chars) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

/// Trocea un texto largo en partes de unos `size` caracteres, que se solapan
/// `overlap` para que una idea a caballo entre dos partes esté entera en una.
/// Corta en fin de párrafo o de frase cuando puede.
pub fn chunks(text: &str, size: usize, overlap: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= size {
        return if text.trim().is_empty() {
            Vec::new()
        } else {
            vec![text.trim().to_owned()]
        };
    }
    let mut parts = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let limit = (start + size).min(chars.len());
        let mut end = limit;
        if limit < chars.len() {
            // El mejor corte de la segunda mitad: párrafo, frase o espacio.
            let half = start + size / 2;
            let find = |wanted: &dyn Fn(usize) -> bool| (half..limit).rev().find(|at| wanted(*at));
            end = find(&|at| chars[at] == '\n' && chars.get(at + 1) == Some(&'\n'))
                .or_else(|| {
                    find(&|at| {
                        matches!(chars[at], '.' | '!' | '?' | '\n')
                            && chars.get(at + 1).is_some_and(|next| next.is_whitespace())
                    })
                })
                .or_else(|| find(&|at| chars[at].is_whitespace()))
                .map_or(limit, |at| at + 1);
        }
        let part: String = chars[start..end].iter().collect();
        if !part.trim().is_empty() {
            parts.push(part.trim().to_owned());
        }
        if end >= chars.len() {
            break;
        }
        start = end.saturating_sub(overlap).max(start + 1);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_becomes_text_without_scripts_or_styles() {
        let html = "<html><head><style>p{color:red}</style><title>x</title></head>\
                    <body><p>Hola&nbsp;<b>Ana</b> &amp; Luis</p><script>alert(1)</script>\
                    <div>Segunda l&iacute;nea<br>tercera</div></body></html>";
        let text = strip_html(html);
        assert!(text.contains("Hola Ana & Luis"), "{text}");
        assert!(!text.contains("alert") && !text.contains("color"), "{text}");
        assert!(text.contains("nea\ntercera"), "{text}");
        assert_eq!(strip_html("sin cerrar <b"), "sin cerrar ");
        assert_eq!(readable(Some("  "), Some("<p>a</p>")).trim(), "a");
        assert_eq!(readable(Some("texto"), Some("<p>a</p>")), "texto");
    }

    #[test]
    fn quotes_signatures_and_legal_notices_are_dropped() {
        let text = "Hola Ana:\n\nTe confirmo   la reunión del jueves.\n> y esto lo citaba\n\nUn saludo\n\n\
                    AVISO: Este mensaje y sus adjuntos son confidenciales y se dirigen solo a su destinatario.\n\n\
                    El lun, 2 mar 2026 a las 10:00, Ana <ana@cuelebre.test> escribió:\n> ¿Quedamos?\n";
        assert_eq!(
            own_words(text),
            "Hola Ana:\n\nTe confirmo la reunión del jueves.\n\nUn saludo"
        );
        assert_eq!(own_words("Vale.\n-- \nLuis\nDirector"), "Vale.");
        assert_eq!(own_words("Perfecto\n\nEnviado desde mi iPhone"), "Perfecto");
        assert_eq!(
            own_words("Sí.\n\nDe: Ana\nEnviado: lunes\nPara: Luis\nAsunto: x\n\nTexto viejo"),
            "Sí."
        );
        assert_eq!(own_words("Ok\n\n-----Original Message-----\nviejo"), "Ok");
        // Hablar de confidencialidad en el cuerpo no convierte el párrafo en aviso.
        let body = "El contrato es confidencial.\n\nGracias";
        assert_eq!(own_words(body), body);
        // Dos puntos al final no bastan para ser una cita.
        assert_eq!(
            own_words("Te paso la lista:\n\n- uno"),
            "Te paso la lista:\n\n- uno"
        );
    }

    #[test]
    fn long_texts_are_cut_at_sentence_ends_with_overlap() {
        let sentence = "Esta es una frase de prueba con varias palabras. ";
        let text = sentence.repeat(40);
        let parts = chunks(&text, 400, 60);
        assert!(parts.len() > 4);
        for part in &parts {
            assert!(part.chars().count() <= 400);
            assert!(part.ends_with('.'), "{part:?}");
        }
        // Lo último de una parte vuelve a estar al principio de la siguiente.
        let tail: String = parts[0]
            .chars()
            .rev()
            .take(20)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        assert!(parts[1].contains(tail.trim()), "{tail:?} en {:?}", parts[1]);
        assert_eq!(chunks("corto", 400, 60), ["corto"]);
        assert!(chunks("   ", 400, 60).is_empty());
        // Sin espacios también se trocea, y no se queda dando vueltas.
        assert_eq!(chunks(&"ñ".repeat(1000), 400, 60).len(), 3);
        assert_eq!(truncate("añoñ", 2), "añ");
    }

    #[test]
    fn dates_are_civil() {
        assert_eq!(date_time(0), "1970-01-01 00:00");
        assert_eq!(date_time(1_709_251_199), "2024-02-29 23:59");
        assert_eq!(date_time(-1), "1969-12-31 23:59");
        assert_eq!(date_time(1_772_445_600), "2026-03-02 10:00");
    }
}
