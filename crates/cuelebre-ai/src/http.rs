// SPDX-License-Identifier: GPL-3.0-only

//! Peticiones HTTP a un proveedor y lectura de respuestas en flujo (SSE).

use std::time::Duration;

use serde_json::Value;

use crate::provider::{AiError, Result};

/// Cuánto se espera a que el proveedor empiece a responder.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Cuánto puede pasar sin que llegue nada en mitad de una respuesta.
const IDLE_TIMEOUT: Duration = Duration::from_secs(120);
/// Tamaño máximo de una respuesta que no llega en flujo.
const MAX_BODY: usize = 32 * 1024 * 1024;

pub fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .user_agent(concat!("Cuelebre/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| AiError::Connect(error.to_string()))
}

/// Une la dirección base con una ruta, sin barras de más ni de menos.
pub fn join(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

fn connect_error(error: &reqwest::Error) -> AiError {
    // El texto de reqwest incluye la dirección, que puede llevar datos del
    // usuario; basta con decir qué clase de fallo es.
    let what = if error.is_timeout() {
        "no responde a tiempo"
    } else if error.is_connect() {
        "no se alcanza el servidor"
    } else {
        "se cortó la conexión"
    };
    AiError::Connect(what.to_owned())
}

/// Convierte una respuesta de error en algo que decir al usuario.
pub fn api_error(status: u16, body: &str) -> AiError {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let error = parsed.as_ref().map(|value| &value["error"]);
    let kind = error
        .and_then(|error| error["type"].as_str())
        .unwrap_or_default();
    let code = error
        .and_then(|error| error["code"].as_str())
        .unwrap_or_default();
    let detail = error
        .and_then(|error| error["details"]["error_code"].as_str())
        .unwrap_or_default();
    let message = error
        .and_then(|error| error["message"].as_str().or(error.as_str()))
        .map(str::to_owned)
        .unwrap_or_else(|| body.chars().take(300).collect());
    match status {
        401 | 403 => AiError::Auth,
        402 => AiError::Quota,
        429 if code == "insufficient_quota"
            || kind == "insufficient_quota"
            || detail == "enforced_spend_limit_reached" =>
        {
            AiError::Quota
        }
        429 => AiError::RateLimited,
        529 => AiError::Overloaded,
        503 if kind == "overloaded_error" => AiError::Overloaded,
        _ => AiError::Api { status, message },
    }
}

/// Si merece la pena repetir la petición tal cual.
fn worth_retrying(error: &AiError) -> bool {
    matches!(
        error,
        AiError::RateLimited | AiError::Overloaded | AiError::Connect(_)
    ) || matches!(error, AiError::Api { status, .. } if *status >= 500)
}

/// Envía una petición y devuelve la respuesta si el proveedor la acepta.
/// Repite un par de veces ante fallos pasajeros.
pub async fn send(build: impl Fn() -> reqwest::RequestBuilder) -> Result<reqwest::Response> {
    let mut wait = Duration::from_millis(600);
    let mut attempt = 0;
    loop {
        attempt += 1;
        let outcome = match build().send().await {
            Err(error) => Err(connect_error(&error)),
            Ok(response) if response.status().is_success() => Ok(response),
            Ok(response) => {
                let status = response.status().as_u16();
                let body = read_capped(response, 64 * 1024).await.unwrap_or_default();
                Err(api_error(status, &String::from_utf8_lossy(&body)))
            }
        };
        match outcome {
            Err(error) if attempt < 3 && worth_retrying(&error) => {
                tokio::time::sleep(wait).await;
                wait *= 3;
            }
            other => return other,
        }
    }
}

async fn read_capped(mut response: reqwest::Response, cap: usize) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let chunk = tokio::time::timeout(IDLE_TIMEOUT, response.chunk())
            .await
            .map_err(|_| AiError::Connect("no responde a tiempo".to_owned()))?
            .map_err(|error| connect_error(&error))?;
        let Some(chunk) = chunk else { break };
        if body.len() + chunk.len() > cap {
            return Err(AiError::Format("respuesta demasiado grande".to_owned()));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Lee una respuesta JSON entera.
pub async fn json(response: reqwest::Response) -> Result<Value> {
    let body = read_capped(response, MAX_BODY).await?;
    serde_json::from_slice(&body).map_err(|error| AiError::Format(error.to_string()))
}

/// Un evento de un flujo SSE.
#[derive(Debug, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

/// Trocea un flujo SSE según llegan los bytes.
#[derive(Default)]
pub struct SseParser {
    pending: Vec<u8>,
}

impl SseParser {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.pending.extend_from_slice(bytes);
        let mut events = Vec::new();
        loop {
            // Un evento termina en una línea en blanco, con `\n` o `\r\n`.
            let end = self
                .pending
                .windows(2)
                .position(|pair| pair == b"\n\n")
                .map(|at| (at, 2))
                .into_iter()
                .chain(
                    self.pending
                        .windows(4)
                        .position(|four| four == b"\r\n\r\n")
                        .map(|at| (at, 4)),
                )
                .min();
            let Some((at, skip)) = end else { break };
            let raw: Vec<u8> = self.pending.drain(..at + skip).collect();
            let text = String::from_utf8_lossy(&raw[..at]);
            let mut event = String::new();
            let mut data: Vec<&str> = Vec::new();
            for line in text.lines() {
                if let Some(value) = line.strip_prefix("event:") {
                    event = value.trim().to_owned();
                } else if let Some(value) = line.strip_prefix("data:") {
                    data.push(value.strip_prefix(' ').unwrap_or(value));
                }
            }
            if !data.is_empty() {
                events.push(SseEvent {
                    event,
                    data: data.join("\n"),
                });
            }
        }
        events
    }
}

/// Lee un flujo SSE hasta el final, pasando cada evento a `on_event`. Si
/// `on_event` devuelve `false`, deja de leer.
pub async fn read_sse(
    mut response: reqwest::Response,
    mut on_event: impl FnMut(SseEvent) -> Result<bool> + Send,
) -> Result<()> {
    let mut parser = SseParser::default();
    loop {
        let chunk = tokio::time::timeout(IDLE_TIMEOUT, response.chunk())
            .await
            .map_err(|_| AiError::Connect("no responde a tiempo".to_owned()))?
            .map_err(|error| connect_error(&error))?;
        let Some(chunk) = chunk else { return Ok(()) };
        for event in parser.push(&chunk) {
            if !on_event(event)? {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_cut_wherever_the_bytes_happen_to_split() {
        let mut parser = SseParser::default();
        assert!(parser.push(b"event: a\ndata: {\"x\"").is_empty());
        let events = parser.push(b":1}\n\ndata: uno\ndata: dos\r\n\r\ndata: [DO");
        assert_eq!(
            events,
            vec![
                SseEvent {
                    event: "a".into(),
                    data: "{\"x\":1}".into()
                },
                SseEvent {
                    event: String::new(),
                    data: "uno\ndos".into()
                },
            ]
        );
        assert_eq!(parser.push(b"NE]\n\n")[0].data, "[DONE]");
    }

    #[test]
    fn provider_errors_become_something_to_tell_the_user() {
        assert!(matches!(api_error(401, "{}"), AiError::Auth));
        assert!(matches!(
            api_error(
                429,
                r#"{"error":{"type":"rate_limit_error","message":"x"}}"#
            ),
            AiError::RateLimited
        ));
        assert!(matches!(
            api_error(
                429,
                r#"{"error":{"code":"insufficient_quota","message":"x"}}"#
            ),
            AiError::Quota
        ));
        assert!(matches!(api_error(529, "{}"), AiError::Overloaded));
        let AiError::Api { status, message } = api_error(
            400,
            r#"{"error":{"type":"invalid_request_error","message":"mal"}}"#,
        ) else {
            panic!()
        };
        assert_eq!((status, message.as_str()), (400, "mal"));
        assert_eq!(join("http://a/v1/", "/models"), "http://a/v1/models");
    }
}
