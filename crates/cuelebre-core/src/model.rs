// SPDX-License-Identifier: GPL-3.0-only

//! Tipos compartidos por el almacenamiento y la sincronización.

use serde::{Deserialize, Serialize};

/// Una dirección de correo con su nombre visible, si lo tiene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub name: Option<String>,
    /// Vacío cuando la cabecera no contenía una dirección válida.
    pub email: String,
}

impl Address {
    /// Verdadero si tiene forma de dirección de correo. No es una validación
    /// completa: evita los envíos que el servidor rechazaría seguro.
    pub fn looks_valid(&self) -> bool {
        let Some((user, domain)) = self.email.split_once('@') else {
            return false;
        };
        !user.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
            && !self
                .email
                .contains(|c: char| c.is_whitespace() || c.is_control() || "<>,;".contains(c))
    }
}

/// Papel de una carpeta, según SPECIAL-USE (RFC 6154) o su nombre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderRole {
    Inbox,
    Sent,
    Drafts,
    Trash,
    Junk,
    Archive,
    /// «Todos» de Gmail.
    All,
    Flagged,
    Important,
}

impl FolderRole {
    /// Nombre estable con el que se guarda en la base de datos.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Sent => "sent",
            Self::Drafts => "drafts",
            Self::Trash => "trash",
            Self::Junk => "junk",
            Self::Archive => "archive",
            Self::All => "all",
            Self::Flagged => "flagged",
            Self::Important => "important",
        }
    }

    /// Inversa de [`FolderRole::as_str`].
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "inbox" => Self::Inbox,
            "sent" => Self::Sent,
            "drafts" => Self::Drafts,
            "trash" => Self::Trash,
            "junk" => Self::Junk,
            "archive" => Self::Archive,
            "all" => Self::All,
            "flagged" => Self::Flagged,
            "important" => Self::Important,
            _ => return None,
        })
    }
}

/// Marcas de un mensaje que Cuelebre entiende. El resto se conserva aparte.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageFlags {
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub draft: bool,
    pub deleted: bool,
}

#[cfg(test)]
mod tests {
    use super::Address;

    #[test]
    fn obviously_wrong_addresses_are_refused() {
        let valid = |email: &str| {
            Address {
                name: None,
                email: email.to_owned(),
            }
            .looks_valid()
        };
        assert!(valid("ana@cuelebre.test"));
        assert!(valid("ana.perez+x@correo.example.org"));
        for bad in [
            "",
            "ana",
            "@x.test",
            "ana@",
            "ana@local",
            "ana @x.test",
            "ana@x.test, otro@x.test",
            "ana@x.test\r\nBcc: z@x.test",
            "<ana@x.test>",
            "ana@.test",
        ] {
            assert!(!valid(bad), "{bad:?}");
        }
    }
}
