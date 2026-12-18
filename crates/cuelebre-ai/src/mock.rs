// SPDX-License-Identifier: GPL-3.0-only

//! Un modelo de mentira, para probar sin red lo que se construye encima.

use std::sync::Mutex;

use crate::provider::{
    AiError, Block, Boxed, ChatRequest, Embedder, Model, OnText, Reply, Result, Stop, Usage,
};

/// Responde lo que se le ha dejado preparado, en orden, y apunta lo que se le pide.
#[derive(Default)]
pub struct Scripted {
    replies: Mutex<Vec<Result<Reply>>>,
    pub seen: Mutex<Vec<ChatRequest>>,
}

impl Scripted {
    pub fn new() -> Self {
        Self::default()
    }

    /// Añade una respuesta de solo texto.
    pub fn say(self, text: &str) -> Self {
        self.reply(vec![Block::Text(text.to_owned())], Stop::End)
    }

    /// Añade una respuesta que pide una herramienta.
    pub fn call(self, id: &str, name: &str, input: serde_json::Value) -> Self {
        self.reply(
            vec![Block::ToolUse {
                id: id.to_owned(),
                name: name.to_owned(),
                input,
            }],
            Stop::ToolUse,
        )
    }

    pub fn reply(self, blocks: Vec<Block>, stop: Stop) -> Self {
        self.replies.lock().unwrap().push(Ok(Reply {
            blocks,
            stop,
            usage: Usage {
                input: 100,
                output: 10,
                cached: 0,
            },
        }));
        self
    }

    pub fn fail(self, error: AiError) -> Self {
        self.replies.lock().unwrap().push(Err(error));
        self
    }

    /// Lo que se le pidió en la petición número `index`.
    pub fn request(&self, index: usize) -> ChatRequest {
        self.seen.lock().unwrap()[index].clone()
    }

    pub fn requests(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

impl Model for Scripted {
    fn chat<'a>(
        &'a self,
        request: &'a ChatRequest,
        on_text: OnText<'a>,
    ) -> Boxed<'a, Result<Reply>> {
        Box::pin(async move {
            self.seen.lock().unwrap().push(request.clone());
            let mut replies = self.replies.lock().unwrap();
            if replies.is_empty() {
                return Err(AiError::Format(
                    "el modelo de prueba no tiene más respuestas".to_owned(),
                ));
            }
            let reply = replies.remove(0)?;
            // El texto llega a trozos, como en la realidad.
            let text = reply.text();
            let middle = text
                .char_indices()
                .nth(text.chars().count() / 2)
                .map_or(0, |(at, _)| at);
            for part in [&text[..middle], &text[middle..]] {
                if !part.is_empty() {
                    on_text(part);
                }
            }
            Ok(reply)
        })
    }
}

/// Vectores deterministas: cada palabra cae en una casilla según sus letras.
/// Dos textos con palabras en común quedan cerca. Sirve para probar la
/// fontanería, no la calidad.
pub struct WordBag {
    pub size: usize,
}

impl Embedder for WordBag {
    fn id(&self) -> String {
        format!("prueba/{}", self.size)
    }

    fn embed<'a>(&'a self, texts: &'a [String]) -> Boxed<'a, Result<Vec<Vec<f32>>>> {
        Box::pin(async move {
            Ok(texts
                .iter()
                .map(|text| {
                    let mut vector = vec![0.0f32; self.size];
                    for word in text
                        .to_lowercase()
                        .split(|c: char| !c.is_alphanumeric())
                        .filter(|word| word.chars().count() > 2)
                    {
                        let slot = word.bytes().fold(5381u64, |hash, byte| {
                            hash.wrapping_mul(33) ^ u64::from(byte)
                        });
                        vector[(slot % self.size as u64) as usize] += 1.0;
                    }
                    vector
                })
                .collect())
        })
    }
}
