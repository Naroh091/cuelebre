// SPDX-License-Identifier: GPL-3.0-only

//! Servicios que hablan como la API de OpenAI: OpenAI, OpenRouter, Mistral,
//! LiteLLM, vLLM, LM Studio, Ollama y pasarelas internas.
//!
//! No todos saben lo mismo. Lo que cada uno admite se averigua con la prueba
//! de conexión ([`crate::probe`]) y aquí se respeta: a quien no entiende un
//! esquema se le pide el JSON de palabra.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use crate::config::{Endpoint, Secret};
use crate::http;
use crate::provider::{
    AiError, Block, Boxed, ChatRequest, Embedder, Message, Model, OnText, Reply, Result, Role,
    Stop, Usage,
};

/// Textos por petición al calcular vectores.
const EMBED_BATCH: usize = 32;

pub struct OpenAi {
    http: reqwest::Client,
    endpoint: Endpoint,
    secret: Secret,
    /// Algunos servicios rechazan que se les pida el recuento de tokens en
    /// el flujo. Se descubre al primer error y no se vuelve a pedir.
    asks_usage: AtomicBool,
}

fn messages_json(request: &ChatRequest, schema_by_word: bool) -> Vec<Value> {
    let mut messages = Vec::new();
    let mut system = request.system.clone();
    if schema_by_word && let Some(schema) = &request.schema {
        system.push_str(
            "\n\nResponde únicamente con un objeto JSON, sin texto alrededor, que cumpla este esquema:\n",
        );
        system.push_str(&schema.to_string());
    }
    if !system.is_empty() {
        messages.push(json!({"role": "system", "content": system}));
    }
    for Message { role, blocks } in &request.messages {
        let text: String = blocks
            .iter()
            .filter_map(|block| match block {
                Block::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        match role {
            Role::Assistant => {
                let calls: Vec<Value> = blocks
                    .iter()
                    .filter_map(|block| match block {
                        Block::ToolUse { id, name, input } => Some(json!({
                            "id": id,
                            "type": "function",
                            "function": {"name": name, "arguments": input.to_string()},
                        })),
                        _ => None,
                    })
                    .collect();
                let mut message = json!({"role": "assistant"});
                message["content"] = if text.is_empty() {
                    Value::Null
                } else {
                    json!(text)
                };
                if !calls.is_empty() {
                    message["tool_calls"] = json!(calls);
                }
                if !text.is_empty() || !calls.is_empty() {
                    messages.push(message);
                }
            }
            Role::User => {
                // Los resultados de herramientas van antes que el texto nuevo.
                for block in blocks {
                    if let Block::ToolResult {
                        id,
                        content,
                        is_error,
                    } = block
                    {
                        let content = if *is_error {
                            format!("Error: {content}")
                        } else {
                            content.clone()
                        };
                        messages
                            .push(json!({"role": "tool", "tool_call_id": id, "content": content}));
                    }
                }
                if !text.is_empty() {
                    messages.push(json!({"role": "user", "content": text}));
                }
            }
        }
    }
    messages
}

pub(crate) fn body(request: &ChatRequest, endpoint: &Endpoint, usage: bool) -> Value {
    let capabilities = endpoint.capabilities();
    let mut body = json!({
        "model": request.model,
        "stream": true,
        "messages": messages_json(request, !capabilities.structured),
    });
    if usage {
        body["stream_options"] = json!({"include_usage": true});
    }
    if !request.tools.is_empty() {
        body["tools"] = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.schema,
                    },
                })
            })
            .collect();
    }
    if capabilities.structured
        && let Some(schema) = &request.schema
    {
        body["response_format"] = json!({
            "type": "json_schema",
            "json_schema": {"name": "respuesta", "schema": schema, "strict": true},
        });
    }
    body
}

/// Reconstruye la respuesta a partir de los trozos del flujo.
#[derive(Default)]
pub(crate) struct Assembler {
    text: String,
    /// Identificador, nombre y argumentos (en JSON, a trozos) de cada orden.
    calls: Vec<(String, String, String)>,
    finish: Option<String>,
    usage: Usage,
}

impl Assembler {
    pub(crate) fn event(&mut self, data: &str) -> Result<Option<String>> {
        if data.trim() == "[DONE]" {
            return Ok(None);
        }
        let chunk: Value =
            serde_json::from_str(data).map_err(|error| AiError::Format(error.to_string()))?;
        if let Some(error) = chunk.get("error").filter(|error| !error.is_null()) {
            return Err(AiError::Api {
                status: 200,
                message: error["message"].as_str().unwrap_or("error").to_owned(),
            });
        }
        let usage = &chunk["usage"];
        if let Some(input) = usage["prompt_tokens"].as_u64() {
            self.usage.input = input;
            self.usage.output = usage["completion_tokens"].as_u64().unwrap_or(0);
            self.usage.cached = usage["prompt_tokens_details"]["cached_tokens"]
                .as_u64()
                .unwrap_or(0);
        }
        let choice = &chunk["choices"][0];
        if let Some(finish) = choice["finish_reason"].as_str() {
            self.finish = Some(finish.to_owned());
        }
        let delta = &choice["delta"];
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            let index = call["index"].as_u64().unwrap_or(self.calls.len() as u64) as usize;
            while self.calls.len() <= index {
                self.calls.push(Default::default());
            }
            let (id, name, arguments) = &mut self.calls[index];
            if let Some(more) = call["id"].as_str() {
                id.push_str(more);
            }
            if let Some(more) = call["function"]["name"].as_str() {
                name.push_str(more);
            }
            if let Some(more) = call["function"]["arguments"].as_str() {
                arguments.push_str(more);
            }
        }
        match delta["content"].as_str() {
            Some(text) if !text.is_empty() => {
                self.text.push_str(text);
                Ok(Some(text.to_owned()))
            }
            _ => Ok(None),
        }
    }

    pub(crate) fn finish(self) -> Result<Reply> {
        let stop = match self.finish.as_deref() {
            Some("stop") => Stop::End,
            Some("tool_calls" | "function_call") => Stop::ToolUse,
            Some("length") => Stop::MaxTokens,
            Some("content_filter") => return Err(AiError::Refused),
            Some(_) => Stop::Other,
            // Hay servidores que no dicen por qué terminan.
            None if !self.text.is_empty() || !self.calls.is_empty() => Stop::End,
            None => return Err(AiError::Format("la respuesta llegó vacía".to_owned())),
        };
        let mut blocks = Vec::new();
        if !self.text.is_empty() {
            blocks.push(Block::Text(self.text));
        }
        for (position, (id, name, arguments)) in self.calls.into_iter().enumerate() {
            if name.is_empty() {
                continue;
            }
            let input = if arguments.trim().is_empty() {
                json!({})
            } else {
                match serde_json::from_str(&arguments) {
                    Ok(input) => input,
                    Err(_) if stop == Stop::MaxTokens => continue,
                    Err(error) => return Err(AiError::Format(error.to_string())),
                }
            };
            blocks.push(Block::ToolUse {
                id: if id.is_empty() {
                    format!("orden-{position}")
                } else {
                    id
                },
                name,
                input,
            });
        }
        let stop = if stop != Stop::MaxTokens
            && blocks
                .iter()
                .any(|block| matches!(block, Block::ToolUse { .. }))
        {
            Stop::ToolUse
        } else {
            stop
        };
        Ok(Reply {
            blocks,
            stop,
            usage: self.usage,
        })
    }
}

impl OpenAi {
    pub fn new(endpoint: Endpoint, secret: Secret) -> Result<Self> {
        endpoint.check()?;
        Ok(Self {
            http: http::client()?,
            endpoint,
            secret,
            asks_usage: AtomicBool::new(true),
        })
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut builder = self
            .http
            .request(method, http::join(&self.endpoint.base_url, path));
        if !self.secret.key.is_empty() {
            builder = builder.bearer_auth(&self.secret.key);
        }
        for (name, value) in &self.secret.headers {
            builder = builder.header(name, value);
        }
        builder
    }

    async fn stream(
        &self,
        request: &ChatRequest,
        usage: bool,
        on_text: OnText<'_>,
    ) -> Result<Reply> {
        let body = body(request, &self.endpoint, usage);
        let response = http::send(|| {
            self.request(reqwest::Method::POST, "chat/completions")
                .json(&body)
        })
        .await?;
        let mut assembler = Assembler::default();
        http::read_sse(response, |event| {
            if event.data.trim() == "[DONE]" {
                return Ok(false);
            }
            if let Some(text) = assembler.event(&event.data)? {
                on_text(&text);
            }
            Ok(true)
        })
        .await?;
        assembler.finish()
    }

    /// Modelos que ofrece el servicio.
    pub async fn models(&self) -> Result<Vec<String>> {
        let response = http::send(|| self.request(reqwest::Method::GET, "models")).await?;
        let listed = http::json(response).await?;
        let mut models: Vec<String> = listed["data"]
            .as_array()
            .map(|models| {
                models
                    .iter()
                    .filter_map(|model| model["id"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        models.sort();
        Ok(models)
    }

    /// Un embedder sobre este servicio, con el modelo indicado.
    pub fn embedder(self, model: String) -> OpenAiEmbedder {
        OpenAiEmbedder {
            service: self,
            model,
        }
    }
}

impl Model for OpenAi {
    fn chat<'a>(
        &'a self,
        request: &'a ChatRequest,
        on_text: OnText<'a>,
    ) -> Boxed<'a, Result<Reply>> {
        Box::pin(async move {
            let usage = self.asks_usage.load(Ordering::Relaxed);
            match self.stream(request, usage, on_text).await {
                Err(AiError::Api {
                    status: 400 | 422, ..
                }) if usage => {
                    self.asks_usage.store(false, Ordering::Relaxed);
                    self.stream(request, false, on_text).await
                }
                other => other,
            }
        })
    }
}

pub struct OpenAiEmbedder {
    service: OpenAi,
    model: String,
}

impl Embedder for OpenAiEmbedder {
    fn id(&self) -> String {
        format!("{}/{}", self.service.endpoint.id, self.model)
    }

    fn embed<'a>(&'a self, texts: &'a [String]) -> Boxed<'a, Result<Vec<Vec<f32>>>> {
        Box::pin(async move {
            let mut vectors = Vec::with_capacity(texts.len());
            for batch in texts.chunks(EMBED_BATCH) {
                let body = json!({"model": self.model, "input": batch});
                let response = http::send(|| {
                    self.service
                        .request(reqwest::Method::POST, "embeddings")
                        .json(&body)
                })
                .await?;
                let answer = http::json(response).await?;
                let mut rows: Vec<(u64, Vec<f32>)> = answer["data"]
                    .as_array()
                    .ok_or_else(|| AiError::Format("faltan los vectores".to_owned()))?
                    .iter()
                    .enumerate()
                    .map(|(position, row)| {
                        let vector = row["embedding"]
                            .as_array()
                            .map(|numbers| {
                                numbers
                                    .iter()
                                    .map(|number| number.as_f64().unwrap_or(0.0) as f32)
                                    .collect::<Vec<f32>>()
                            })
                            .unwrap_or_default();
                        (row["index"].as_u64().unwrap_or(position as u64), vector)
                    })
                    .collect();
                rows.sort_by_key(|(index, _)| *index);
                if rows.len() != batch.len() || rows.iter().any(|(_, vector)| vector.is_empty()) {
                    return Err(AiError::Format(
                        "los vectores no cuadran con los textos".to_owned(),
                    ));
                }
                vectors.extend(rows.into_iter().map(|(_, vector)| vector));
            }
            Ok(vectors)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Capabilities, Kind};
    use crate::provider::ToolSpec;

    fn endpoint(structured: bool) -> Endpoint {
        Endpoint {
            id: "e".into(),
            name: "E".into(),
            kind: Kind::OpenAi,
            base_url: "https://api.example.com/v1".into(),
            header_names: vec![],
            models: vec![],
            capabilities: Some(Capabilities {
                stream: true,
                tools: true,
                structured,
                embeddings: false,
            }),
            prices: vec![],
        }
    }

    fn request() -> ChatRequest {
        ChatRequest {
            model: "m".into(),
            system: "Eres breve.".into(),
            messages: vec![
                Message::user("Hola"),
                Message::assistant(vec![
                    Block::Opaque(json!({"type": "thinking"})),
                    Block::ToolUse {
                        id: "c1".into(),
                        name: "buscar".into(),
                        input: json!({"q": "x"}),
                    },
                ]),
                Message {
                    role: Role::User,
                    blocks: vec![Block::ToolResult {
                        id: "c1".into(),
                        content: "nada".into(),
                        is_error: true,
                    }],
                },
            ],
            tools: vec![ToolSpec {
                name: "buscar".into(),
                description: "Busca".into(),
                schema: json!({"type": "object"}),
            }],
            schema: Some(json!({"type": "object", "properties": {"ok": {"type": "boolean"}}})),
            max_tokens: 1000,
            effort: Default::default(),
        }
    }

    #[test]
    fn the_request_is_translated_to_the_other_dialect() {
        let body = body(&request(), &endpoint(true), true);
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(
            messages[2]["tool_calls"][0]["function"]["arguments"],
            "{\"q\":\"x\"}"
        );
        assert!(messages[2]["content"].is_null());
        assert_eq!(
            messages[3],
            json!({"role": "tool", "tool_call_id": "c1", "content": "Error: nada"})
        );
        assert_eq!(body["response_format"]["json_schema"]["strict"], true);
        assert_eq!(body["tools"][0]["function"]["name"], "buscar");
        assert_eq!(body["stream_options"]["include_usage"], true);
    }

    #[test]
    fn a_service_that_knows_no_schemas_is_asked_in_words() {
        let body = body(&request(), &endpoint(false), false);
        assert!(body.get("response_format").is_none());
        assert!(body.get("stream_options").is_none());
        let system = body["messages"][0]["content"].as_str().unwrap();
        assert!(
            system.contains("objeto JSON") && system.contains("\"ok\""),
            "{system}"
        );
    }

    #[test]
    fn a_stream_becomes_text_tool_calls_and_usage() {
        let mut assembler = Assembler::default();
        let mut text = String::new();
        for data in [
            r#"{"choices":[{"delta":{"role":"assistant","content":""}}]}"#,
            r#"{"choices":[{"delta":{"content":"Mi"}}]}"#,
            r#"{"choices":[{"delta":{"content":"ro."}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c7","function":{"name":"buscar","arguments":""}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"q\":\"a"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"b\"}"}}]},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":20,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":8}}}"#,
            "[DONE]",
        ] {
            if let Some(more) = assembler.event(data).unwrap() {
                text.push_str(&more);
            }
        }
        let reply = assembler.finish().unwrap();
        assert_eq!(text, "Miro.");
        assert_eq!(reply.stop, Stop::ToolUse);
        assert_eq!(
            reply.usage,
            Usage {
                input: 20,
                output: 5,
                cached: 8
            }
        );
        assert_eq!(
            reply.tool_uses(),
            vec![("c7", "buscar", &json!({"q": "ab"}))]
        );
    }

    #[test]
    fn odd_servers_are_tolerated_and_filters_are_refusals() {
        // Sin motivo de fin ni identificador de la orden.
        let mut quiet = Assembler::default();
        quiet
            .event(r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"eco","arguments":"{}"}}]}}]}"#)
            .unwrap();
        let reply = quiet.finish().unwrap();
        assert_eq!(reply.stop, Stop::ToolUse);
        assert_eq!(reply.tool_uses()[0].0, "orden-0");

        let mut filtered = Assembler::default();
        filtered
            .event(r#"{"choices":[{"delta":{},"finish_reason":"content_filter"}]}"#)
            .unwrap();
        assert!(matches!(filtered.finish(), Err(AiError::Refused)));
        assert!(matches!(
            Assembler::default().finish(),
            Err(AiError::Format(_))
        ));
        assert!(matches!(
            Assembler::default().event(r#"{"error":{"message":"modelo no encontrado"}}"#),
            Err(AiError::Api { .. })
        ));
    }
}
