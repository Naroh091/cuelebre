// SPDX-License-Identifier: GPL-3.0-only

//! Núcleo de Cuelebre: modelo de datos, lectura de mensajes y almacenamiento.

pub mod agent;
pub mod assist;
pub mod clean;
mod correspondent;
pub mod draft;
pub mod mime;
pub mod model;
pub mod permit;
pub mod query;
mod snapshot;
pub mod store;
pub mod task;
pub mod vector;
pub mod view;

pub use draft::{Draft, DraftAttachment, DraftContent, DraftMode, NewAttachment, RemoteDraft};
pub use model::{Address, FolderRole, MessageFlags};
pub use store::{Account, Arrival, Found, Store, StoreError};
pub use task::{Mark, Task, TaskKind, TaskState};

/// Versión del núcleo.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert!(!super::VERSION.is_empty());
    }
}
