// SPDX-License-Identifier: GPL-3.0-only

//! Configuración de la IA: a qué servicios se puede llamar y para qué.
//!
//! Lo que se guarda aquí no lleva secretos. La clave de cada servicio y los
//! valores de sus cabeceras van aparte, en el llavero del sistema.

use serde::{Deserialize, Serialize};

use crate::provider::{AiError, Result};

/// Dirección de la API de Anthropic.
pub const ANTHROPIC_URL: &str = "https://api.anthropic.com";
/// Dirección de Ollama en esta máquina.
pub const OLLAMA_URL: &str = "http://localhost:11434/v1";

/// Modelos de Claude que se proponen al añadir Anthropic.
pub const CLAUDE_CAPABLE: &str = "claude-opus-5-5";
pub const CLAUDE_FAST: &str = "claude-haiku-5-5";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Anthropic,
    /// Cualquier servicio que hable como la API de OpenAI.
    OpenAi,
    /// Modelos en la propia máquina. Habla como OpenAI y no pide clave.
    Ollama,
}

/// Qué sabe hacer un servicio, según la última prueba de conexión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Capabilities {
    /// Responde según escribe.
    pub stream: bool,
    /// Sabe pedir herramientas.
    pub tools: bool,
    /// Respeta un esquema JSON en la respuesta.
    pub structured: bool,
    /// Calcula vectores para la búsqueda por significado.
    pub embeddings: bool,
}

impl Capabilities {
    pub const ALL: Self = Self {
        stream: true,
        tools: true,
        structured: true,
        embeddings: false,
    };
}

/// Precio de un modelo, en dólares por millón de tokens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Price {
    pub model: String,
    pub input: f64,
    pub output: f64,
}

/// Un servicio de IA configurado por el usuario.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub base_url: String,
    /// Nombres de las cabeceras de más; sus valores están en el llavero.
    #[serde(default)]
    pub header_names: Vec<String>,
    /// Modelos que el servicio dice tener, para elegir sin teclear.
    #[serde(default)]
    pub models: Vec<String>,
    /// `None` si aún no se ha probado la conexión.
    #[serde(default)]
    pub capabilities: Option<Capabilities>,
    /// Precios que el usuario ha indicado, para calcular el gasto.
    #[serde(default)]
    pub prices: Vec<Price>,
}

impl Endpoint {
    /// Si la dirección es de esta misma máquina.
    pub fn is_local(&self) -> bool {
        let rest = self
            .base_url
            .split_once("://")
            .map_or(self.base_url.as_str(), |(_, rest)| rest);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        // Sin usuario delante: `http://localhost@evil.example` no es local.
        if authority.contains('@') {
            return false;
        }
        let host = if let Some(inner) = authority.strip_prefix('[') {
            inner.split(']').next().unwrap_or_default()
        } else {
            authority.split(':').next().unwrap_or_default()
        };
        matches!(host, "localhost" | "127.0.0.1" | "::1")
    }

    /// Comprueba que la dirección se puede usar: cifrada, salvo en local.
    pub fn check(&self) -> Result<()> {
        let url = self.base_url.trim();
        if url.starts_with("https://") || (url.starts_with("http://") && self.is_local()) {
            Ok(())
        } else if url.starts_with("http://") {
            Err(AiError::Setup(
                "la dirección debe empezar por https://, salvo que sea de este equipo".to_owned(),
            ))
        } else {
            Err(AiError::Setup("la dirección no es válida".to_owned()))
        }
    }

    pub fn capabilities(&self) -> Capabilities {
        self.capabilities.unwrap_or(match self.kind {
            Kind::Anthropic => Capabilities::ALL,
            // Sin probar no se sabe; las herramientas se intentan, que es
            // como se averigua. El esquema no: hay servicios que lo rechazan.
            _ => Capabilities {
                stream: true,
                tools: true,
                ..Capabilities::default()
            },
        })
    }
}

/// Lo secreto de un servicio. Se guarda entero, en JSON, en el llavero.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Secret {
    #[serde(default)]
    pub key: String,
    /// Cabeceras de más: nombre y valor.
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

/// Un modelo concreto de un servicio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRef {
    pub endpoint: String,
    pub model: String,
}

/// Para qué se usa cada modelo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    /// Tareas frecuentes y sencillas: clasificar el correo que llega.
    Fast,
    /// Redactar, resumir y responder preguntas.
    Capable,
    /// Vectores para la búsqueda por significado.
    Embed,
}

/// Toda la configuración de la IA, tal como se guarda en los ajustes.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiConfig {
    pub endpoints: Vec<Endpoint>,
    pub fast: Option<ModelRef>,
    pub capable: Option<ModelRef>,
    pub embed: Option<ModelRef>,
    /// Cuentas de correo cuyo contenido se puede enviar a la IA. Ninguna, de
    /// entrada: hay que dar permiso cuenta por cuenta.
    pub accounts: Vec<String>,
    /// Carpetas (por su ruta) cuyo correo nunca se envía.
    pub excluded_folders: Vec<String>,
    /// Remitentes o dominios cuyo correo nunca se envía.
    pub excluded_senders: Vec<String>,
    /// Tope de gasto al mes, en dólares. `None`: sin tope.
    pub monthly_limit: Option<f64>,
    /// Clasificar el correo según llega.
    pub triage: bool,
    /// Normas del usuario para el correo que llega, en sus palabras.
    pub rules: Vec<String>,
    /// Cuentas que se indexan para la búsqueda por significado.
    pub indexed_accounts: Vec<String>,
}

impl AiConfig {
    pub fn endpoint(&self, id: &str) -> Option<&Endpoint> {
        self.endpoints.iter().find(|endpoint| endpoint.id == id)
    }

    pub fn model_for(&self, purpose: Purpose) -> Option<&ModelRef> {
        match purpose {
            Purpose::Fast => self.fast.as_ref().or(self.capable.as_ref()),
            Purpose::Capable => self.capable.as_ref().or(self.fast.as_ref()),
            Purpose::Embed => self.embed.as_ref(),
        }
    }

    /// Si el correo de esta cuenta se puede enviar a la IA.
    pub fn allows_account(&self, account_id: &str) -> bool {
        self.accounts.iter().any(|id| id == account_id)
    }

    /// Si un remitente está entre los excluidos, por dirección o por dominio.
    pub fn excludes_sender(&self, email: &str) -> bool {
        let email = email.trim().to_lowercase();
        let domain = email.rsplit_once('@').map_or("", |(_, domain)| domain);
        self.excluded_senders.iter().any(|entry| {
            let entry = entry.trim().trim_start_matches('@').to_lowercase();
            !entry.is_empty()
                && (entry == email || entry == domain || domain.ends_with(&format!(".{entry}")))
        })
    }

    pub fn excludes_folder(&self, path: &str) -> bool {
        self.excluded_folders.iter().any(|entry| entry == path)
    }

    /// Precio de un modelo: el que haya puesto el usuario o, si es un modelo
    /// de Claude conocido, el de la tarifa pública.
    pub fn price(&self, endpoint: &Endpoint, model: &str) -> Option<(f64, f64)> {
        if let Some(price) = endpoint.prices.iter().find(|price| price.model == model) {
            return Some((price.input, price.output));
        }
        if endpoint.kind != Kind::Anthropic {
            return None;
        }
        // Dólares por millón de tokens, de entrada y de salida.
        const KNOWN: &[(&str, f64, f64)] = &[
            ("claude-fable-5-2", 8.0, 40.0),
            ("claude-fable-5-1", 10.0, 50.0),
            ("claude-fable-5", 10.0, 50.0),
            ("claude-opus-5-5", 4.0, 20.0),
            ("claude-opus-5", 5.0, 25.0),
            ("claude-opus-4-8", 5.0, 25.0),
            ("claude-opus-4-7", 5.0, 25.0),
            ("claude-opus-4-6", 5.0, 25.0),
            ("claude-sonnet-5-5", 2.0, 10.0),
            ("claude-sonnet-5", 2.0, 10.0),
            ("claude-sonnet-4-6", 3.0, 15.0),
            ("claude-haiku-5-5", 0.1, 0.5),
            ("claude-haiku-4-5", 1.0, 5.0),
        ];
        KNOWN
            .iter()
            .find(|(name, ..)| *name == model)
            .map(|(_, input, output)| (*input, *output))
    }

    /// Coste de una petición en millonésimas de dólar, si se conoce el precio.
    pub fn cost_micros(
        &self,
        endpoint: &Endpoint,
        model: &str,
        usage: crate::provider::Usage,
    ) -> Option<i64> {
        let (input, output) = self.price(endpoint, model)?;
        // Lo servido de caché cuesta una décima parte en Anthropic; en los
        // demás se cuenta entero, que es pasarse y no quedarse corto.
        let cached = if endpoint.kind == Kind::Anthropic {
            usage.cached.min(usage.input)
        } else {
            0
        };
        let fresh = usage.input - cached;
        let dollars_per_million =
            fresh as f64 * input + cached as f64 * input * 0.1 + usage.output as f64 * output;
        Some(dollars_per_million.round() as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::Usage;

    fn endpoint(kind: Kind, url: &str) -> Endpoint {
        Endpoint {
            id: "e".into(),
            name: "E".into(),
            kind,
            base_url: url.into(),
            header_names: vec![],
            models: vec![],
            capabilities: None,
            prices: vec![],
        }
    }

    #[test]
    fn only_local_addresses_may_go_unencrypted() {
        assert!(endpoint(Kind::Ollama, OLLAMA_URL).check().is_ok());
        assert!(
            endpoint(Kind::OpenAi, "http://127.0.0.1:1234/v1")
                .check()
                .is_ok()
        );
        assert!(endpoint(Kind::OpenAi, "http://[::1]:8080").check().is_ok());
        assert!(
            endpoint(Kind::OpenAi, "https://api.example.com/v1")
                .check()
                .is_ok()
        );
        assert!(
            endpoint(Kind::OpenAi, "http://api.example.com/v1")
                .check()
                .is_err()
        );
        assert!(
            endpoint(Kind::OpenAi, "http://localhost@example.com/v1")
                .check()
                .is_err()
        );
        assert!(
            endpoint(Kind::OpenAi, "http://localhost.example.com/v1")
                .check()
                .is_err()
        );
        assert!(endpoint(Kind::OpenAi, "ftp://localhost").check().is_err());
    }

    #[test]
    fn senders_are_excluded_by_address_or_domain() {
        let config = AiConfig {
            excluded_senders: vec!["banco.example".into(), "Ana@Cuelebre.test".into()],
            ..AiConfig::default()
        };
        assert!(config.excludes_sender("avisos@banco.example"));
        assert!(config.excludes_sender("x@correo.banco.example"));
        assert!(config.excludes_sender("ana@cuelebre.test"));
        assert!(!config.excludes_sender("luis@cuelebre.test"));
        assert!(!config.excludes_sender("x@otrobanco.example"));
    }

    #[test]
    fn known_models_have_a_price_and_cached_input_costs_less() {
        let config = AiConfig::default();
        let claude = endpoint(Kind::Anthropic, ANTHROPIC_URL);
        let usage = Usage {
            input: 1_000_000,
            output: 100_000,
            cached: 500_000,
        };
        // 0,5 M a 4 $ + 0,5 M a 0,4 $ + 0,1 M a 20 $ = 4,2 $.
        assert_eq!(
            config.cost_micros(&claude, "claude-opus-5-5", usage),
            Some(4_200_000)
        );
        assert_eq!(config.cost_micros(&claude, "otro", usage), None);
        let other = endpoint(Kind::OpenAi, "https://x.example");
        assert_eq!(config.cost_micros(&other, "claude-opus-5-5", usage), None);
    }
}
