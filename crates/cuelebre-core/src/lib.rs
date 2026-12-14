// SPDX-License-Identifier: GPL-3.0-only

//! Núcleo de Cuelebre: modelo de dominio, base de datos local y la API que
//! usan la interfaz, la CLI y el servidor MCP.

/// Versión del núcleo, tomada del manifiesto del crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_set() {
        assert!(!VERSION.is_empty());
    }
}
