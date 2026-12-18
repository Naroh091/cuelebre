// SPDX-License-Identifier: GPL-3.0-only

//! Lo común a todos los proveedores: qué se pide a un modelo y qué devuelve.
//!
//! Cada proveedor traduce estas piezas a su propio formato. Lo que no tiene
//! equivalente en los demás (el razonamiento firmado de Anthropic, por ejemplo)
//! viaja como un bloque [`Block::Opaque`] que solo entiende quien lo produjo.

use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Errores al hablar con un proveedor, redactados para enseñarlos tal cual.
#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("no se pudo conectar con el proveedor de IA: {0}")]
    Connect(String),
    #[error("el proveedor de IA no acepta la clave")]
    Auth,
    #[error("el proveedor de IA pide esperar: demasiadas peticiones seguidas")]
    RateLimited,
    #[error("la cuenta del proveedor de IA no tiene saldo o ha llegado a su límite")]
    Quota,
    #[error("el proveedor de IA está saturado; prueba dentro de un momento")]
    Overloaded,
    #[error("el modelo ha declinado responder a esta petición")]
    Refused,
    #[error("el proveedor de IA respondió con un error ({status}): {message}")]
    Api { status: u16, message: String },
    #[error("el proveedor de IA devolvió algo que no se entiende: {0}")]
    Format(String),
    #[error("se ha llegado al límite de gasto de este mes para la IA")]
    Budget,
    #[error("la IA no está configurada: {0}")]
    Setup(String),
    #[error("cancelado")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, AiError>;

pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

/// Un trozo de un mensaje.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Text(String),
    /// El modelo pide usar una herramienta.
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    /// Lo que devolvió una herramienta.
    ToolResult {
        id: String,
        content: String,
        is_error: bool,
    },
    /// Algo propio del proveedor, que hay que devolverle sin tocar.
    Opaque(Value),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub role: Role,
    pub blocks: Vec<Block>,
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            blocks: vec![Block::Text(text.into())],
        }
    }

    pub fn assistant(blocks: Vec<Block>) -> Self {
        Self {
            role: Role::Assistant,
            blocks,
        }
    }
}

/// Una herramienta que el modelo puede pedir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// Esquema JSON de sus argumentos.
    pub schema: Value,
}

/// Cuánto empeño se pide. Solo lo entienden algunos modelos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Effort {
    Low,
    #[default]
    Medium,
    High,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChatRequest {
    pub model: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    /// Si está, la respuesta debe ser un objeto JSON con este esquema.
    pub schema: Option<Value>,
    pub max_tokens: u32,
    pub effort: Effort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    End,
    ToolUse,
    /// Se cortó por longitud: la respuesta está incompleta.
    MaxTokens,
    Other,
}

/// Lo que ha costado una petición, en tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Usage {
    /// Entrada completa, incluida la parte servida de caché.
    pub input: u64,
    pub output: u64,
    /// Parte de la entrada que el proveedor ya tenía guardada.
    pub cached: u64,
}

impl Usage {
    pub fn add(&mut self, other: Usage) {
        self.input += other.input;
        self.output += other.output;
        self.cached += other.cached;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub blocks: Vec<Block>,
    pub stop: Stop,
    pub usage: Usage,
}

impl Reply {
    /// Todo el texto de la respuesta.
    pub fn text(&self) -> String {
        self.blocks
            .iter()
            .filter_map(|block| match block {
                Block::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn tool_uses(&self) -> Vec<(&str, &str, &Value)> {
        self.blocks
            .iter()
            .filter_map(|block| match block {
                Block::ToolUse { id, name, input } => Some((id.as_str(), name.as_str(), input)),
                _ => None,
            })
            .collect()
    }
}

/// Recibe el texto según llega.
pub type OnText<'a> = &'a mut (dyn FnMut(&str) + Send);

/// Un modelo de lenguaje, sea de quien sea.
pub trait Model: Send + Sync {
    fn chat<'a>(
        &'a self,
        request: &'a ChatRequest,
        on_text: OnText<'a>,
    ) -> Boxed<'a, Result<Reply>>;
}

/// Algo que convierte textos en vectores.
pub trait Embedder: Send + Sync {
    /// Nombre que distingue estos vectores de los de otro modelo.
    fn id(&self) -> String;
    fn embed<'a>(&'a self, texts: &'a [String]) -> Boxed<'a, Result<Vec<Vec<f32>>>>;
}

/// Saca el primer objeto JSON de un texto que puede traer algo alrededor.
pub fn json_in(text: &str) -> Result<Value> {
    let trimmed = text.trim();
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return Ok(value);
    }
    let start = trimmed.find('{');
    let end = trimmed.rfind('}');
    if let (Some(start), Some(end)) = (start, end)
        && start < end
        && let Ok(value) = serde_json::from_str::<Value>(&trimmed[start..=end])
    {
        return Ok(value);
    }
    Err(AiError::Format("se esperaba un objeto JSON".to_owned()))
}

/// Pide una respuesta con forma fija y la interpreta.
pub async fn structured<T: serde::de::DeserializeOwned>(
    model: &dyn Model,
    request: &ChatRequest,
) -> Result<(T, Usage)> {
    debug_assert!(request.schema.is_some());
    let reply = model.chat(request, &mut |_| {}).await?;
    if reply.stop == Stop::MaxTokens {
        return Err(AiError::Format("la respuesta quedó cortada".to_owned()));
    }
    let value = json_in(&reply.text())?;
    let parsed =
        serde_json::from_value(value).map_err(|error| AiError::Format(error.to_string()))?;
    Ok((parsed, reply.usage))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_is_found_even_with_text_around_it() {
        assert_eq!(json_in("{\"a\":1}").unwrap()["a"], 1);
        assert_eq!(
            json_in("Aquí va:\n```json\n{\"a\": 2}\n```").unwrap()["a"],
            2
        );
        assert!(json_in("nada").is_err());
    }
}
