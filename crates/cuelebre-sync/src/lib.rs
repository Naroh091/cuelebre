// SPDX-License-Identifier: GPL-3.0-only

//! Motor de sincronización de Cuelebre.

pub mod account;
pub mod discover;
pub mod drafts;
pub mod imap;
pub mod oauth;
pub mod search;
pub mod smtp;
pub mod sync;
pub mod tasks;

pub use cuelebre_core::VERSION;
