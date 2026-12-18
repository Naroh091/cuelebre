// SPDX-License-Identifier: GPL-3.0-only

//! La misma petición contra las tres clases de servicio, con un servidor de
//! mentira en esta máquina que habla los dos dialectos.

use std::sync::{Arc, Mutex};

use cuelebre_ai::config::{Endpoint, Kind, Secret};
use cuelebre_ai::{
    AiError, ChatRequest, Effort, Message, ToolSpec, connect, connect_embedder, probe,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Una petición recibida: primera línea, cabeceras en minúsculas y cuerpo.
#[derive(Debug, Clone)]
struct Seen {
    line: String,
    headers: String,
    body: Value,
}

type Log = Arc<Mutex<Vec<Seen>>>;

fn sse(events: &[Value], named: bool) -> String {
    let mut out = String::new();
    for event in events {
        if named {
            out.push_str(&format!("event: {}\n", event["type"].as_str().unwrap()));
        }
        out.push_str(&format!("data: {event}\n\n"));
    }
    if !named {
        out.push_str("data: [DONE]\n\n");
    }
    out
}

fn answer(seen: &Seen) -> (u16, &'static str, String) {
    let body = &seen.body;
    if seen.line.starts_with("GET") {
        let models = json!({"data": [{"id": "modelo-b"}, {"id": "modelo-a"}]});
        return (200, "application/json", models.to_string());
    }
    if seen.line.contains("/embeddings") {
        let data: Vec<Value> = body["input"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            // Desordenados, para comprobar que se recolocan.
            .rev()
            .map(|(index, text)| {
                json!({"index": index, "embedding": [text.as_str().unwrap().len(), 1.5]})
            })
            .collect();
        return (200, "application/json", json!({"data": data}).to_string());
    }
    if body["model"] == "sin-saldo" {
        let error = json!({"error": {"code": "insufficient_quota", "message": "sin saldo"}});
        return (429, "application/json", error.to_string());
    }
    let wants_tool = body["tools"]
        .as_array()
        .is_some_and(|tools| !tools.is_empty());
    if seen.line.contains("/v1/messages") {
        let mut events =
            vec![json!({"type": "message_start", "message": {"usage": {"input_tokens": 12}}})];
        if wants_tool {
            events.push(json!({"type": "content_block_start", "index": 0,
                "content_block": {"type": "tool_use", "id": "t1", "name": "eco", "input": {}}}));
            events.push(json!({"type": "content_block_delta", "index": 0,
                "delta": {"type": "input_json_delta", "partial_json": "{\"texto\":\"hola\"}"}}));
        } else {
            events.push(json!({"type": "content_block_start", "index": 0,
                "content_block": {"type": "text", "text": ""}}));
            for part in ["Buenos ", "días."] {
                events.push(json!({"type": "content_block_delta", "index": 0,
                    "delta": {"type": "text_delta", "text": part}}));
            }
        }
        events.push(json!({"type": "message_delta",
            "delta": {"stop_reason": if wants_tool { "tool_use" } else { "end_turn" }},
            "usage": {"output_tokens": 4}}));
        events.push(json!({"type": "message_stop"}));
        return (200, "text/event-stream", sse(&events, true));
    }
    let mut events = Vec::new();
    if wants_tool && body["model"] != "sin-herramientas" {
        events.push(
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "t1",
            "function": {"name": "eco", "arguments": "{\"texto\":\"hola\"}"}}]},
            "finish_reason": "tool_calls"}]}),
        );
    } else if body.get("response_format").is_some() {
        events.push(json!({"choices": [{"delta": {"content": "{\"par\": true}"}, "finish_reason": "stop"}]}));
    } else {
        for part in ["Buenos ", "días."] {
            events.push(json!({"choices": [{"delta": {"content": part}}]}));
        }
        events.push(json!({"choices": [{"delta": {}, "finish_reason": "stop"}]}));
    }
    events.push(json!({"choices": [], "usage": {"prompt_tokens": 12, "completion_tokens": 4}}));
    (200, "text/event-stream", sse(&events, false))
}

/// Arranca el servidor y devuelve su dirección y lo que va recibiendo.
async fn server() -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let log: Log = Arc::default();
    let seen_by_server = log.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let log = seen_by_server.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buffer = [0u8; 4096];
                let (head, body) = loop {
                    let read = socket.read(&mut buffer).await.unwrap();
                    raw.extend_from_slice(&buffer[..read]);
                    let Some(split) = raw.windows(4).position(|four| four == b"\r\n\r\n") else {
                        continue;
                    };
                    let head = String::from_utf8_lossy(&raw[..split]).to_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .map_or(0, |value| value.trim().parse().unwrap());
                    if raw.len() >= split + 4 + length {
                        break (head, raw[split + 4..split + 4 + length].to_vec());
                    }
                };
                let seen = Seen {
                    line: String::from_utf8_lossy(&raw)
                        .lines()
                        .next()
                        .unwrap()
                        .to_owned(),
                    headers: head,
                    body: serde_json::from_slice(&body).unwrap_or(Value::Null),
                };
                let (status, kind, text) = answer(&seen);
                log.lock().unwrap().push(seen);
                let response = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                    text.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            });
        }
    });
    (address, log)
}

fn endpoint(kind: Kind, address: &str) -> Endpoint {
    Endpoint {
        id: "prueba".into(),
        name: "Prueba".into(),
        kind,
        base_url: match kind {
            Kind::Anthropic => address.to_owned(),
            _ => format!("{address}/v1"),
        },
        header_names: vec!["x-equipo".into()],
        models: vec![],
        capabilities: None,
        prices: vec![],
    }
}

fn secret() -> Secret {
    Secret {
        key: "clave-de-prueba".into(),
        headers: vec![("x-equipo".into(), "correo".into())],
    }
}

fn request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.into(),
        system: "Saluda.".into(),
        messages: vec![Message::user("Hola")],
        max_tokens: 500,
        effort: Effort::Low,
        ..ChatRequest::default()
    }
}

#[tokio::test]
async fn the_same_request_works_with_the_three_kinds_of_provider() {
    let (address, log) = server().await;
    for kind in [Kind::Anthropic, Kind::OpenAi, Kind::Ollama] {
        let service = connect(&endpoint(kind, &address), secret()).unwrap();
        let mut streamed = Vec::new();
        let reply = service
            .chat(&request("modelo-a"), &mut |text| {
                streamed.push(text.to_owned())
            })
            .await
            .unwrap();
        assert_eq!(reply.text(), "Buenos días.", "{kind:?}");
        assert_eq!(streamed, ["Buenos ", "días."], "{kind:?}");
        assert_eq!((reply.usage.input, reply.usage.output), (12, 4), "{kind:?}");

        let mut with_tool = request("modelo-a");
        with_tool.tools = vec![ToolSpec {
            name: "eco".into(),
            description: "Repite".into(),
            schema: json!({"type": "object"}),
        }];
        let reply = service.chat(&with_tool, &mut |_| {}).await.unwrap();
        assert_eq!(
            reply.tool_uses(),
            vec![("t1", "eco", &json!({"texto": "hola"}))],
            "{kind:?}"
        );
    }
    let log = log.lock().unwrap();
    // Cada dialecto se autentica a su manera, y las cabeceras de más viajan.
    assert!(log[0].line.starts_with("POST /v1/messages"));
    assert!(log[0].headers.contains("x-api-key: clave-de-prueba"));
    assert!(log[0].headers.contains("anthropic-version: 2026-10-21"));
    assert!(log[2].line.starts_with("POST /v1/chat/completions"));
    assert!(
        log[2]
            .headers
            .contains("authorization: bearer clave-de-prueba")
    );
    assert!(
        log.iter()
            .all(|seen| seen.headers.contains("x-equipo: correo"))
    );
    // Fuera de la dirección oficial no se pide el relevo entre modelos.
    assert!(log[0].body.get("fallbacks").is_none());
}

#[tokio::test]
async fn testing_a_connection_finds_out_what_the_service_can_do() {
    let (address, _) = server().await;
    let found = probe(&endpoint(Kind::OpenAi, &address), secret(), "modelo-a")
        .await
        .unwrap();
    assert_eq!(found.models, ["modelo-a", "modelo-b"]);
    let capabilities = found.capabilities.unwrap();
    assert!(capabilities.stream && capabilities.tools && capabilities.structured);

    let found = probe(
        &endpoint(Kind::OpenAi, &address),
        secret(),
        "sin-herramientas",
    )
    .await
    .unwrap();
    assert!(!found.capabilities.unwrap().tools);

    // Sin modelo, solo se enumeran los que hay.
    let found = probe(&endpoint(Kind::Ollama, &address), Secret::default(), "")
        .await
        .unwrap();
    assert_eq!(found.capabilities, None);

    let error = probe(&endpoint(Kind::OpenAi, &address), secret(), "sin-saldo")
        .await
        .unwrap_err();
    assert!(matches!(error, AiError::Quota), "{error:?}");
}

#[tokio::test]
async fn vectors_come_back_in_the_order_of_the_texts() {
    let (address, _) = server().await;
    let embedder =
        connect_embedder(&endpoint(Kind::Ollama, &address), Secret::default(), "vec").unwrap();
    let texts: Vec<String> = (1..=40).map(|n| "x".repeat(n)).collect();
    let vectors = embedder.embed(&texts).await.unwrap();
    assert_eq!(vectors.len(), 40);
    for (position, vector) in vectors.iter().enumerate() {
        assert_eq!(vector, &[(position + 1) as f32, 1.5]);
    }
    assert_eq!(embedder.id(), "prueba/vec");
    assert!(connect_embedder(&endpoint(Kind::Anthropic, &address), secret(), "vec").is_err());
}

#[tokio::test]
async fn a_server_that_is_not_there_is_reported_without_its_address() {
    let mut nowhere = endpoint(Kind::OpenAi, "http://127.0.0.1:9");
    nowhere.base_url = "http://127.0.0.1:9/v1".into();
    let service = connect(&nowhere, secret()).unwrap();
    let error = service.chat(&request("m"), &mut |_| {}).await.unwrap_err();
    let text = error.to_string();
    assert!(matches!(error, AiError::Connect(_)), "{text}");
    assert!(!text.contains("127.0.0.1"), "{text}");
}
