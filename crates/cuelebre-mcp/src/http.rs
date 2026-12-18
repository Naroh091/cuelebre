// SPDX-License-Identifier: GPL-3.0-only

//! MCP por HTTP, solo para este equipo.
//!
//! Es la variante mínima del transporte «Streamable HTTP»: cada petición es
//! un POST con un mensaje JSON-RPC y la respuesta vuelve en el mismo POST.
//! No hay flujo del servidor al cliente, porque este servidor nunca inicia
//! nada.
//!
//! Tres cosas lo mantienen cerrado: escucha solo en la interfaz local, exige
//! en cada petición la clave del agente y rechaza las que vienen de una
//! página web, para que ninguna pueda usar el navegador del usuario como
//! puente.

use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

use crate::server::Server;

const MAX_BODY: usize = 1024 * 1024;
const MAX_HEADERS: usize = 100;

/// Compara sin que el tiempo dependa de dónde está la primera diferencia.
fn same(left: &str, right: &str) -> bool {
    left.len() == right.len()
        && left
            .bytes()
            .zip(right.bytes())
            .fold(0, |different, (a, b)| different | (a ^ b))
            == 0
}

/// Verdadero si el origen es de este mismo equipo.
fn local_origin(origin: &str) -> bool {
    let host = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or("");
    let host = host.rsplit_once(':').map_or(host, |(host, _)| host);
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

async fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body.as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn attend(mut stream: TcpStream, server: Arc<Mutex<Server>>, token: Arc<String>) {
    let mut reader = BufReader::new(&mut stream);
    let mut line = String::new();
    if reader.read_line(&mut line).await.is_err() {
        return;
    }
    let mut request = line.split_whitespace();
    let (method, path) = (
        request.next().unwrap_or_default().to_owned(),
        request.next().unwrap_or_default().to_owned(),
    );
    let (mut length, mut authorized, mut foreign) = (0usize, false, false);
    for _ in 0..MAX_HEADERS {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(n) if n > 2 => {}
            _ => break,
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse().unwrap_or(usize::MAX),
            "authorization" => {
                authorized = value
                    .strip_prefix("Bearer ")
                    .is_some_and(|given| same(given.trim(), &token));
            }
            "origin" => foreign = !local_origin(value),
            _ => {}
        }
    }
    let error = |message: &str| format!(r#"{{"error":"{message}"}}"#);
    let refusal = if foreign {
        Some(("403 Forbidden", error("solo se atiende a este equipo")))
    } else if path != "/mcp" {
        Some(("404 Not Found", error("el servidor está en /mcp")))
    } else if method != "POST" {
        Some(("405 Method Not Allowed", error("solo POST")))
    } else if !authorized {
        Some((
            "401 Unauthorized",
            error("falta la clave: Authorization: Bearer …"),
        ))
    } else if length > MAX_BODY {
        Some(("413 Payload Too Large", error("petición demasiado grande")))
    } else {
        None
    };
    if let Some((status, body)) = refusal {
        drop(reader);
        return respond(&mut stream, status, &body).await;
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).await.is_err() {
        return;
    }
    drop(reader);
    let text = String::from_utf8_lossy(&body);
    let answer = server.lock().await.handle_text(&text).await;
    match answer {
        Some(answer) => respond(&mut stream, "200 OK", &answer).await,
        // Solo avisos: no hay nada que contestar.
        None => respond(&mut stream, "202 Accepted", "").await,
    }
}

/// Escucha en una dirección local y atiende para siempre.
pub async fn serve(address: &str, server: Server, token: String) -> std::io::Result<()> {
    let listener = TcpListener::bind(address).await?;
    let local = listener.local_addr()?;
    if !local.ip().is_loopback() {
        return Err(std::io::Error::other(
            "solo se puede escuchar en este equipo (127.0.0.1 o ::1)",
        ));
    }
    eprintln!("Cuelebre MCP en http://{local}/mcp");
    let (server, token) = (Arc::new(Mutex::new(server)), Arc::new(token));
    loop {
        if let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(attend(stream, server.clone(), token.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_machine_counts_as_local() {
        for origin in [
            "http://localhost:3000",
            "http://127.0.0.1",
            "https://localhost",
            "http://[::1]:8080",
        ] {
            assert!(local_origin(origin), "{origin}");
        }
        for origin in [
            "https://ejemplo.test",
            "http://localhost.ejemplo.test",
            "null",
            "http://127.0.0.1.ejemplo.test:80",
        ] {
            assert!(!local_origin(origin), "{origin}");
        }
        assert!(same("cue_abc", "cue_abc"));
        assert!(!same("cue_abc", "cue_abd") && !same("cue_abc", "cue_ab"));
    }
}
