// SPDX-License-Identifier: GPL-3.0-only

//! IA con las claves del usuario.
//!
//! Cuelebre no hace de intermediario: cada petición sale de este equipo hacia
//! el servicio que el usuario ha configurado, con su clave. Hay tres clases de
//! servicio (Anthropic, compatibles con OpenAI y Ollama en local) y todas se
//! usan igual, a través de [`Model`].

pub mod agent;
pub mod anthropic;
pub mod assist;
pub mod config;
pub mod guard;
pub mod http;
pub mod mock;
pub mod openai;
pub mod provider;

use serde::Serialize;
use serde_json::json;

pub use config::{AiConfig, Capabilities, Endpoint, Kind, ModelRef, Purpose, Secret};
pub use provider::{
    AiError, Block, ChatRequest, Effort, Embedder, Message, Model, Reply, Result, Role, Stop,
    ToolSpec, Usage, structured,
};

/// Abre un servicio para conversar con sus modelos.
pub fn connect(endpoint: &Endpoint, secret: Secret) -> Result<Box<dyn Model>> {
    Ok(match endpoint.kind {
        Kind::Anthropic => Box::new(anthropic::Anthropic::new(endpoint.clone(), secret)?),
        Kind::OpenAi | Kind::Ollama => Box::new(openai::OpenAi::new(endpoint.clone(), secret)?),
    })
}

/// Abre un servicio para calcular vectores con uno de sus modelos.
pub fn connect_embedder(
    endpoint: &Endpoint,
    secret: Secret,
    model: &str,
) -> Result<Box<dyn Embedder>> {
    match endpoint.kind {
        Kind::Anthropic => Err(AiError::Setup(
            "Anthropic no calcula vectores; elige otro servicio para la búsqueda por significado"
                .to_owned(),
        )),
        Kind::OpenAi | Kind::Ollama => Ok(Box::new(
            openai::OpenAi::new(endpoint.clone(), secret)?.embedder(model.to_owned()),
        )),
    }
}

/// Resultado de probar la conexión con un servicio.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    /// Modelos que dice tener; vacío si no los enumera.
    pub models: Vec<String>,
    /// Lo que sabe hacer el modelo probado; `None` si no se indicó ninguno.
    pub capabilities: Option<Capabilities>,
}

fn probe_request(model: &str, text: &str) -> ChatRequest {
    ChatRequest {
        model: model.to_owned(),
        messages: vec![Message::user(text)],
        max_tokens: 1024,
        effort: Effort::Low,
        ..ChatRequest::default()
    }
}

/// Comprueba que el servicio responde y qué admite el modelo indicado.
///
/// Hace hasta tres peticiones mínimas. Un fallo de conexión o de clave es un
/// error; que el modelo no sepa usar herramientas o esquemas, no.
pub async fn probe(endpoint: &Endpoint, secret: Secret, model: &str) -> Result<Probe> {
    let models = match endpoint.kind {
        Kind::Anthropic => {
            anthropic::Anthropic::new(endpoint.clone(), secret.clone())?
                .models()
                .await
        }
        Kind::OpenAi | Kind::Ollama => {
            openai::OpenAi::new(endpoint.clone(), secret.clone())?
                .models()
                .await
        }
    };
    let models = match models {
        Ok(models) => models,
        // Hay pasarelas que no enumeran sus modelos: no impide usarlas.
        Err(AiError::Api {
            status: 404 | 405 | 501,
            ..
        }) => Vec::new(),
        Err(error) => return Err(error),
    };
    if model.is_empty() {
        return Ok(Probe {
            models,
            capabilities: None,
        });
    }
    // Para sondear se da por hecho que lo admite todo y se mira qué pasa.
    let mut generous = endpoint.clone();
    generous.capabilities = Some(Capabilities::ALL);
    let service = connect(&generous, secret)?;
    let hello = service
        .chat(
            &probe_request(model, "Responde solo con la palabra: listo"),
            &mut |_| {},
        )
        .await?;
    let mut capabilities = Capabilities {
        stream: !hello.text().is_empty(),
        ..Capabilities::default()
    };
    if endpoint.kind == Kind::Anthropic {
        capabilities.tools = true;
        capabilities.structured = true;
    } else {
        let mut with_tool = probe_request(model, "Usa la herramienta `eco` con el texto «hola».");
        with_tool.tools = vec![ToolSpec {
            name: "eco".to_owned(),
            description: "Repite un texto.".to_owned(),
            schema: json!({
                "type": "object",
                "properties": {"texto": {"type": "string"}},
                "required": ["texto"],
                "additionalProperties": false,
            }),
        }];
        capabilities.tools = matches!(
            service.chat(&with_tool, &mut |_| {}).await,
            Ok(reply) if !reply.tool_uses().is_empty()
        );
        let mut with_schema = probe_request(model, "¿Es par el número 4?");
        with_schema.schema = Some(json!({
            "type": "object",
            "properties": {"par": {"type": "boolean"}},
            "required": ["par"],
            "additionalProperties": false,
        }));
        capabilities.structured = matches!(
            service.chat(&with_schema, &mut |_| {}).await,
            Ok(reply) if provider::json_in(&reply.text()).is_ok_and(|value| value["par"].is_boolean())
        );
    }
    Ok(Probe {
        models,
        capabilities: Some(capabilities),
    })
}

/// Comprueba que un modelo calcula vectores y devuelve su tamaño.
pub async fn probe_embeddings(endpoint: &Endpoint, secret: Secret, model: &str) -> Result<usize> {
    let embedder = connect_embedder(endpoint, secret, model)?;
    let vectors = embedder.embed(&["hola".to_owned()]).await?;
    Ok(vectors.first().map_or(0, Vec::len))
}
