// SPDX-License-Identifier: GPL-3.0-only

//! La API de mensajes de Anthropic, hablada directamente por HTTP: no hay
//! biblioteca oficial para Rust.

use serde_json::{Value, json};

use crate::config::{ANTHROPIC_URL, Endpoint, Secret};
use crate::http;
use crate::provider::{
    AiError, Block, Boxed, ChatRequest, Message, Model, OnText, Reply, Result, Role, Stop, Usage,
};

const API_VERSION: &str = "2026-10-21";
/// Permite que, si un modelo declina una petición, la atienda otro.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

pub struct Anthropic {
    http: reqwest::Client,
    endpoint: Endpoint,
    secret: Secret,
}

/// Modelos que entienden el nivel de empeño. A los demás no se les envía,
/// porque lo rechazan.
fn takes_effort(model: &str) -> bool {
    [
        "claude-fable-",
        "claude-mythos-",
        "claude-opus-5",
        "claude-sonnet-5",
        "claude-haiku-5",
    ]
    .iter()
    .any(|prefix| model.starts_with(prefix))
        || [
            "claude-opus-4-6",
            "claude-opus-4-7",
            "claude-opus-4-8",
            "claude-sonnet-4-6",
        ]
        .contains(&model)
}

/// Modelos cuyos filtros pueden declinar una petición y admiten relevo.
fn takes_fallbacks(model: &str) -> bool {
    [
        "claude-fable-5-2",
        "claude-fable-5-1",
        "claude-opus-5-5",
        "claude-opus-5",
        "claude-sonnet-5-5",
    ]
    .contains(&model)
}

fn block_json(block: &Block) -> Option<Value> {
    Some(match block {
        // La API rechaza los textos vacíos.
        Block::Text(text) if text.is_empty() => return None,
        Block::Text(text) => json!({"type": "text", "text": text}),
        Block::ToolUse { id, name, input } => {
            json!({"type": "tool_use", "id": id, "name": name, "input": input})
        }
        Block::ToolResult {
            id,
            content,
            is_error,
        } => json!({
            "type": "tool_result",
            "tool_use_id": id,
            "content": content,
            "is_error": is_error,
        }),
        Block::Opaque(value) => value.clone(),
    })
}

fn message_json(message: &Message) -> Value {
    json!({
        "role": match message.role {
            Role::User => "user",
            Role::Assistant => "assistant",
        },
        "content": message.blocks.iter().filter_map(block_json).collect::<Vec<_>>(),
    })
}

/// Cuerpo de la petición. `fallbacks` añade el relevo entre modelos.
pub(crate) fn body(request: &ChatRequest, fallbacks: bool) -> Value {
    let mut body = json!({
        "model": request.model,
        "max_tokens": request.max_tokens,
        "stream": true,
        // Lo que se repite de una petición a otra se cobra más barato.
        "cache_control": {"type": "ephemeral"},
        "messages": request.messages.iter().map(message_json).collect::<Vec<_>>(),
    });
    if !request.system.is_empty() {
        body["system"] = json!(request.system);
    }
    if !request.tools.is_empty() {
        body["tools"] = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.schema,
                })
            })
            .collect();
    }
    let mut output = serde_json::Map::new();
    if takes_effort(&request.model) {
        output.insert("effort".into(), json!(request.effort.as_str()));
    }
    if let Some(schema) = &request.schema {
        output.insert(
            "format".into(),
            json!({"type": "json_schema", "schema": schema}),
        );
    }
    if !output.is_empty() {
        body["output_config"] = Value::Object(output);
    }
    if fallbacks {
        body["fallbacks"] = json!("default");
    }
    body
}

/// Reconstruye la respuesta a partir de los eventos del flujo.
#[derive(Default)]
pub(crate) struct Assembler {
    /// Bloques tal como los envía la API, y el JSON parcial de las herramientas.
    blocks: Vec<(Value, String)>,
    stop: Option<String>,
    usage: Usage,
}

impl Assembler {
    /// Procesa un evento. Devuelve el texto nuevo, si lo trae.
    pub(crate) fn event(&mut self, data: &str) -> Result<Option<String>> {
        let event: Value =
            serde_json::from_str(data).map_err(|error| AiError::Format(error.to_string()))?;
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => self.count(&event["message"]["usage"]),
            "content_block_start" => {
                let index = event["index"].as_u64().unwrap_or(0) as usize;
                while self.blocks.len() <= index {
                    self.blocks.push((Value::Null, String::new()));
                }
                self.blocks[index] = (event["content_block"].clone(), String::new());
            }
            "content_block_delta" => {
                let index = event["index"].as_u64().unwrap_or(0) as usize;
                let Some((block, partial)) = self.blocks.get_mut(index) else {
                    return Ok(None);
                };
                let delta = &event["delta"];
                let append = |block: &mut Value, field: &str, more: &str| {
                    let current = block[field].as_str().unwrap_or_default().to_owned();
                    block[field] = json!(current + more);
                };
                match delta["type"].as_str().unwrap_or_default() {
                    "text_delta" => {
                        let text = delta["text"].as_str().unwrap_or_default();
                        append(block, "text", text);
                        return Ok(Some(text.to_owned()));
                    }
                    "input_json_delta" => {
                        partial.push_str(delta["partial_json"].as_str().unwrap_or_default());
                    }
                    "thinking_delta" => {
                        append(
                            block,
                            "thinking",
                            delta["thinking"].as_str().unwrap_or_default(),
                        );
                    }
                    "signature_delta" => {
                        block["signature"] = delta["signature"].clone();
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(stop) = event["delta"]["stop_reason"].as_str() {
                    self.stop = Some(stop.to_owned());
                }
                self.count(&event["usage"]);
            }
            "error" => {
                let kind = event["error"]["type"].as_str().unwrap_or_default();
                let message = event["error"]["message"].as_str().unwrap_or_default();
                return Err(match kind {
                    "overloaded_error" => AiError::Overloaded,
                    "rate_limit_error" => AiError::RateLimited,
                    "authentication_error" | "permission_error" => AiError::Auth,
                    _ => AiError::Api {
                        status: 200,
                        message: message.to_owned(),
                    },
                });
            }
            _ => {}
        }
        Ok(None)
    }

    /// Los recuentos llegan acumulados: se queda el mayor de cada uno.
    fn count(&mut self, usage: &Value) {
        let number = |field: &str| usage[field].as_u64();
        if let Some(fresh) = number("input_tokens") {
            let read = number("cache_read_input_tokens").unwrap_or(0);
            let written = number("cache_creation_input_tokens").unwrap_or(0);
            self.usage.input = self.usage.input.max(fresh + read + written);
            self.usage.cached = self.usage.cached.max(read);
        }
        if let Some(output) = number("output_tokens") {
            self.usage.output = self.usage.output.max(output);
        }
    }

    pub(crate) fn finish(self) -> Result<Reply> {
        let stop = match self.stop.as_deref() {
            Some("end_turn" | "stop_sequence") => Stop::End,
            Some("tool_use") => Stop::ToolUse,
            Some("max_tokens") => Stop::MaxTokens,
            Some("refusal") => return Err(AiError::Refused),
            Some(_) => Stop::Other,
            None => return Err(AiError::Format("la respuesta se cortó a medias".to_owned())),
        };
        let mut blocks = Vec::new();
        for (mut block, partial) in self.blocks {
            match block["type"].as_str().unwrap_or_default() {
                "text" => blocks.push(Block::Text(
                    block["text"].as_str().unwrap_or_default().to_owned(),
                )),
                "tool_use" => {
                    let input = if partial.trim().is_empty() {
                        block["input"].take()
                    } else {
                        match serde_json::from_str(&partial) {
                            Ok(input) => input,
                            // Una orden cortada por longitud no se ejecuta.
                            Err(_) if stop == Stop::MaxTokens => continue,
                            Err(error) => return Err(AiError::Format(error.to_string())),
                        }
                    };
                    blocks.push(Block::ToolUse {
                        id: block["id"].as_str().unwrap_or_default().to_owned(),
                        name: block["name"].as_str().unwrap_or_default().to_owned(),
                        input: if input.is_null() { json!({}) } else { input },
                    });
                }
                "" => {}
                _ => blocks.push(Block::Opaque(block)),
            }
        }
        Ok(Reply {
            blocks,
            stop,
            usage: self.usage,
        })
    }
}

impl Anthropic {
    pub fn new(endpoint: Endpoint, secret: Secret) -> Result<Self> {
        endpoint.check()?;
        Ok(Self {
            http: http::client()?,
            endpoint,
            secret,
        })
    }

    fn is_official(&self) -> bool {
        self.endpoint.base_url.trim_end_matches('/') == ANTHROPIC_URL
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut builder = self
            .http
            .request(method, http::join(&self.endpoint.base_url, path))
            .header("anthropic-version", API_VERSION);
        if !self.secret.key.is_empty() {
            builder = builder.header("x-api-key", &self.secret.key);
        }
        for (name, value) in &self.secret.headers {
            builder = builder.header(name, value);
        }
        builder
    }

    async fn stream(
        &self,
        request: &ChatRequest,
        fallbacks: bool,
        on_text: OnText<'_>,
    ) -> Result<Reply> {
        let body = body(request, fallbacks);
        let response = http::send(|| {
            let builder = self
                .request(reqwest::Method::POST, "v1/messages")
                .json(&body);
            if fallbacks {
                builder.header("anthropic-beta", FALLBACK_BETA)
            } else {
                builder
            }
        })
        .await?;
        let mut assembler = Assembler::default();
        http::read_sse(response, |event| {
            if let Some(text) = assembler.event(&event.data)? {
                on_text(&text);
            }
            Ok(true)
        })
        .await?;
        assembler.finish()
    }

    /// Modelos que ofrece la cuenta.
    pub async fn models(&self) -> Result<Vec<String>> {
        let response =
            http::send(|| self.request(reqwest::Method::GET, "v1/models?limit=100")).await?;
        let listed = http::json(response).await?;
        Ok(listed["data"]
            .as_array()
            .map(|models| {
                models
                    .iter()
                    .filter_map(|model| model["id"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default())
    }
}

impl Model for Anthropic {
    fn chat<'a>(
        &'a self,
        request: &'a ChatRequest,
        on_text: OnText<'a>,
    ) -> Boxed<'a, Result<Reply>> {
        Box::pin(async move {
            let fallbacks = self.is_official() && takes_fallbacks(&request.model);
            match self.stream(request, fallbacks, on_text).await {
                // Una cuenta sin acceso al relevo no debe quedarse sin respuesta.
                Err(AiError::Api {
                    status: 400,
                    message,
                }) if fallbacks && message.contains("fallback") => {
                    self.stream(request, false, on_text).await
                }
                other => other,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{Effort, ToolSpec};

    fn request(model: &str) -> ChatRequest {
        ChatRequest {
            model: model.into(),
            system: "Eres breve.".into(),
            messages: vec![
                Message::user("Hola"),
                Message::assistant(vec![
                    Block::Opaque(json!({"type": "thinking", "thinking": "", "signature": "s"})),
                    Block::Text(String::new()),
                    Block::ToolUse {
                        id: "t1".into(),
                        name: "buscar".into(),
                        input: json!({"q": "x"}),
                    },
                ]),
                Message {
                    role: Role::User,
                    blocks: vec![Block::ToolResult {
                        id: "t1".into(),
                        content: "nada".into(),
                        is_error: false,
                    }],
                },
            ],
            tools: vec![ToolSpec {
                name: "buscar".into(),
                description: "Busca".into(),
                schema: json!({"type": "object"}),
            }],
            schema: None,
            max_tokens: 1000,
            effort: Effort::Low,
        }
    }

    #[test]
    fn the_request_keeps_provider_blocks_and_drops_empty_text() {
        let body = body(&request("claude-opus-5-5"), true);
        assert_eq!(body["output_config"]["effort"], "low");
        assert_eq!(body["fallbacks"], "default");
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
        let assistant = body["messages"][1]["content"].as_array().unwrap();
        assert_eq!(assistant.len(), 2);
        assert_eq!(assistant[0]["signature"], "s");
        assert_eq!(assistant[1]["type"], "tool_use");
        assert_eq!(body["messages"][2]["content"][0]["tool_use_id"], "t1");
        // Nada de muestreo: la versión actual de la API lo rechaza.
        assert!(body.get("temperature").is_none());
        // Un modelo que no entiende el empeño no lo recibe.
        assert!(body_without_effort().get("output_config").is_none());
    }

    fn body_without_effort() -> Value {
        body(&request("claude-haiku-4-5"), false)
    }

    #[test]
    fn a_stream_becomes_text_tool_calls_and_usage() {
        let mut assembler = Assembler::default();
        let mut text = String::new();
        for data in [
            r#"{"type":"message_start","message":{"usage":{"input_tokens":10,"cache_read_input_tokens":90}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"abc"}}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Voy a "}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"buscar."}}"#,
            r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"t9","name":"buscar","input":{}}}"#,
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"q\":"}}"#,
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"\"año\"}"}}"#,
            r#"{"type":"ping"}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":7}}"#,
            r#"{"type":"message_stop"}"#,
        ] {
            if let Some(more) = assembler.event(data).unwrap() {
                text.push_str(&more);
            }
        }
        let reply = assembler.finish().unwrap();
        assert_eq!(text, "Voy a buscar.");
        assert_eq!(reply.stop, Stop::ToolUse);
        assert_eq!(
            reply.usage,
            Usage {
                input: 100,
                output: 7,
                cached: 90
            }
        );
        assert_eq!(
            reply.blocks[0],
            Block::Opaque(json!({"type":"thinking","thinking":"","signature":"abc"}))
        );
        assert_eq!(
            reply.tool_uses(),
            vec![("t9", "buscar", &json!({"q": "año"}))]
        );
    }

    #[test]
    fn refusals_cut_tool_calls_and_stream_errors_are_told_apart() {
        let mut refused = Assembler::default();
        refused
            .event(r#"{"type":"message_delta","delta":{"stop_reason":"refusal"},"usage":{}}"#)
            .unwrap();
        assert!(matches!(refused.finish(), Err(AiError::Refused)));

        // Una orden a medias por falta de espacio no llega a ejecutarse.
        let mut cut = Assembler::default();
        for data in [
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"enviar","input":{}}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"a\":"}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"max_tokens"},"usage":{}}"#,
        ] {
            cut.event(data).unwrap();
        }
        let reply = cut.finish().unwrap();
        assert_eq!(reply.stop, Stop::MaxTokens);
        assert!(reply.tool_uses().is_empty());

        let mut failed = Assembler::default();
        assert!(matches!(
            failed.event(r#"{"type":"error","error":{"type":"overloaded_error","message":"x"}}"#),
            Err(AiError::Overloaded)
        ));
        assert!(matches!(
            Assembler::default().finish(),
            Err(AiError::Format(_))
        ));
    }
}
