// SPDX-License-Identifier: GPL-3.0-only

//! Utilidades para pruebas de integración contra el servidor de correo local
//! definido en `dev/mail/docker-compose.yml`.
//!
//! Los clientes de este crate son deliberadamente mínimos y no dependen de
//! ninguna biblioteca de correo: sirven para preparar y comprobar el estado
//! del servidor, no para probar el motor de sincronización.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// IMAP con STARTTLS opcional; admite autenticación en texto claro.
pub const IMAP_ADDR: &str = "127.0.0.1:31143";
/// IMAP sobre TLS con certificado autofirmado.
pub const IMAPS_ADDR: &str = "127.0.0.1:31993";
/// Submission con STARTTLS opcional.
pub const SUBMISSION_ADDR: &str = "127.0.0.1:31587";
/// Submission sobre TLS con certificado autofirmado.
pub const SUBMISSIONS_ADDR: &str = "127.0.0.1:31465";
/// API e interfaz web de Mailpit, que captura el correo saliente.
pub const MAILPIT_ADDR: &str = "127.0.0.1:8025";

/// Contraseña válida para cualquier usuario del servidor de pruebas.
pub const PASSWORD: &str = "cuelebre";
/// Cuenta que recibe los correos de ejemplo de `dev/mail/fixtures`.
pub const FIXTURES_USER: &str = "ana@cuelebre.test";
/// Cuenta que recibe los buzones generados para pruebas de volumen.
pub const BULK_USER: &str = "carga@cuelebre.test";

const IO_TIMEOUT: Duration = Duration::from_secs(30);

/// Raíz del repositorio.
pub fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Directorio con los correos de ejemplo (`*.eml`).
pub fn fixtures_dir() -> PathBuf {
    workspace_root().join("dev/mail/fixtures")
}

/// Rutas de los correos de ejemplo, ordenadas por nombre.
pub fn fixture_paths() -> io::Result<Vec<PathBuf>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(fixtures_dir())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "eml"))
        .collect();
    paths.sort();
    Ok(paths)
}

/// Espera a que el servidor IMAP acepte conexiones.
pub fn wait_until_ready(timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        match Imap::connect() {
            Ok(_) => return Ok(()),
            Err(err) if Instant::now() >= deadline => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("el servidor de correo no responde en {IMAP_ADDR}: {err}"),
                ));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

/// Convierte los saltos de línea a CRLF, como exigen IMAP y SMTP.
pub fn to_crlf(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(message.len() + message.len() / 40);
    let mut previous = 0u8;
    for &byte in message {
        if byte == b'\n' && previous != b'\r' {
            out.push(b'\r');
        }
        out.push(byte);
        previous = byte;
    }
    out
}

fn connect(addr: &str) -> io::Result<TcpStream> {
    let addr = addr
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| io::Error::other("dirección no válida"))?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    Ok(stream)
}

fn read_line(reader: &mut BufReader<TcpStream>) -> io::Result<String> {
    let mut raw = Vec::new();
    if reader.read_until(b'\n', &mut raw)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "conexión cerrada",
        ));
    }
    Ok(String::from_utf8_lossy(&raw).trim_end().to_owned())
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Cliente IMAP mínimo en texto claro.
///
/// No interpreta literales en las respuestas, así que solo sirve para órdenes
/// con respuestas de una línea (LOGIN, STATUS, LIST, APPEND, STORE...).
pub struct Imap {
    reader: BufReader<TcpStream>,
    next_tag: u32,
}

impl Imap {
    /// Conecta y lee el saludo del servidor.
    pub fn connect() -> io::Result<Self> {
        let mut reader = BufReader::new(connect(IMAP_ADDR)?);
        let greeting = read_line(&mut reader)?;
        if !greeting.starts_with("* OK") {
            return Err(io::Error::other(format!(
                "saludo IMAP inesperado: {greeting}"
            )));
        }
        Ok(Self {
            reader,
            next_tag: 0,
        })
    }

    /// Conecta e inicia sesión con la contraseña del servidor de pruebas.
    pub fn login(user: &str) -> io::Result<Self> {
        let mut imap = Self::connect()?;
        imap.command(&format!("LOGIN {} {}", quote(user), quote(PASSWORD)))?;
        Ok(imap)
    }

    fn tag(&mut self) -> String {
        self.next_tag += 1;
        format!("T{}", self.next_tag)
    }

    fn read_response(&mut self, tag: &str) -> io::Result<Vec<String>> {
        let mut lines = Vec::new();
        loop {
            let line = read_line(&mut self.reader)?;
            if let Some(status) = line
                .strip_prefix(tag)
                .and_then(|rest| rest.strip_prefix(' '))
            {
                lines.push(line.clone());
                return if status.starts_with("OK") {
                    Ok(lines)
                } else {
                    Err(io::Error::other(format!("IMAP: {line}")))
                };
            }
            lines.push(line);
        }
    }

    /// Envía una orden y devuelve todas las líneas de la respuesta, incluida
    /// la línea final etiquetada. Falla si el servidor no responde OK.
    pub fn command(&mut self, command: &str) -> io::Result<Vec<String>> {
        let tag = self.tag();
        self.reader
            .get_mut()
            .write_all(format!("{tag} {command}\r\n").as_bytes())?;
        self.read_response(&tag)
    }

    /// Añade un mensaje a un buzón. `flags` usa la sintaxis IMAP (`\Seen \Flagged`)
    /// e `internal_date` el formato `"05-Nov-2026 08:30:00 +0100"`.
    pub fn append(
        &mut self,
        mailbox: &str,
        flags: &str,
        internal_date: Option<&str>,
        message: &[u8],
    ) -> io::Result<()> {
        let tag = self.tag();
        let date = internal_date
            .map(|date| format!(" {}", quote(date)))
            .unwrap_or_default();
        let header = format!(
            "{tag} APPEND {} ({flags}){date} {{{}+}}\r\n",
            quote(mailbox),
            message.len()
        );
        let stream = self.reader.get_mut();
        stream.write_all(header.as_bytes())?;
        stream.write_all(message)?;
        stream.write_all(b"\r\n")?;
        self.read_response(&tag).map(|_| ())
    }

    /// Capacidades anunciadas tras iniciar sesión.
    pub fn capabilities(&mut self) -> io::Result<Vec<String>> {
        let lines = self.command("CAPABILITY")?;
        Ok(lines
            .iter()
            .filter_map(|line| line.strip_prefix("* CAPABILITY "))
            .flat_map(|caps| caps.split_whitespace().map(str::to_owned))
            .collect())
    }

    /// Número de mensajes de un buzón.
    pub fn message_count(&mut self, mailbox: &str) -> io::Result<u32> {
        let lines = self.command(&format!("STATUS {} (MESSAGES)", quote(mailbox)))?;
        lines
            .iter()
            .find_map(|line| {
                let (_, rest) = line.split_once("(MESSAGES ")?;
                rest.trim_end_matches(')').parse().ok()
            })
            .ok_or_else(|| io::Error::other("respuesta STATUS sin MESSAGES"))
    }
}

/// Envía un mensaje por el puerto de submission autenticándose como `user`.
pub fn submit(user: &str, from: &str, recipients: &[&str], message: &[u8]) -> io::Result<()> {
    fn expect(reader: &mut BufReader<TcpStream>, code: &str) -> io::Result<()> {
        loop {
            let line = read_line(reader)?;
            if !line.starts_with(code) {
                return Err(io::Error::other(format!(
                    "SMTP: se esperaba {code}, llegó: {line}"
                )));
            }
            // Las respuestas multilínea usan «250-»; la última línea, «250 ».
            if line.as_bytes().get(3) != Some(&b'-') {
                return Ok(());
            }
        }
    }
    fn send(reader: &mut BufReader<TcpStream>, line: &str, code: &str) -> io::Result<()> {
        reader
            .get_mut()
            .write_all(format!("{line}\r\n").as_bytes())?;
        expect(reader, code)
    }

    let mut reader = BufReader::new(connect(SUBMISSION_ADDR)?);
    expect(&mut reader, "220")?;
    send(&mut reader, "EHLO cuelebre-testkit.test", "250")?;
    let credentials = base64(format!("\0{user}\0{PASSWORD}").as_bytes());
    send(&mut reader, &format!("AUTH PLAIN {credentials}"), "235")?;
    send(&mut reader, &format!("MAIL FROM:<{from}>"), "250")?;
    for recipient in recipients {
        send(&mut reader, &format!("RCPT TO:<{recipient}>"), "250")?;
    }
    send(&mut reader, "DATA", "354")?;

    // Transparencia de puntos (RFC 5321, 4.5.2).
    let mut data = Vec::with_capacity(message.len() + 16);
    for line in to_crlf(message).split_inclusive(|&byte| byte == b'\n') {
        if line.first() == Some(&b'.') {
            data.push(b'.');
        }
        data.extend_from_slice(line);
    }
    if !data.ends_with(b"\r\n") {
        data.extend_from_slice(b"\r\n");
    }
    data.extend_from_slice(b".\r\n");
    reader.get_mut().write_all(&data)?;
    expect(&mut reader, "250")?;
    send(&mut reader, "QUIT", "221")
}

fn mailpit_request(method: &str, path: &str) -> io::Result<String> {
    let mut stream = connect(MAILPIT_ADDR)?;
    stream.write_all(
        format!("{method} {path} HTTP/1.0\r\nHost: {MAILPIT_ADDR}\r\nContent-Length: 0\r\n\r\n")
            .as_bytes(),
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let (head, body) = response
        .split_once("\r\n\r\n")
        .ok_or_else(|| io::Error::other("respuesta HTTP sin cuerpo"))?;
    let status = head.lines().next().unwrap_or_default();
    if !status.contains(" 200") {
        return Err(io::Error::other(format!("Mailpit: {status}")));
    }
    Ok(body.to_owned())
}

/// Busca en el correo saliente capturado por Mailpit y devuelve el JSON de su
/// API (`/api/v1/search`). La consulta solo admite caracteres sin codificar.
pub fn mailpit_search(query: &str) -> io::Result<String> {
    let encoded: String = query
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                (byte as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect();
    mailpit_request("GET", &format!("/api/v1/search?query={encoded}"))
}

/// Borra todo el correo saliente capturado por Mailpit.
pub fn mailpit_clear() -> io::Result<()> {
    mailpit_request("DELETE", "/api/v1/messages").map(|_| ())
}

fn base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let bytes = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let group = u32::from(bytes[0]) << 16 | u32::from(bytes[1]) << 8 | u32::from(bytes[2]);
        for index in 0..4 {
            if index <= chunk.len() {
                out.push(ALPHABET[(group >> (18 - 6 * index) & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc_4648_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn to_crlf_normalizes_only_bare_line_feeds() {
        assert_eq!(to_crlf(b"a\nb\r\nc\n"), b"a\r\nb\r\nc\r\n");
    }

    #[test]
    fn fixtures_are_present() {
        assert!(fixture_paths().unwrap().len() >= 10);
    }
}
