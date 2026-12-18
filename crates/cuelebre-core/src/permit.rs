// SPDX-License-Identifier: GPL-3.0-only

//! Quién puede hacer qué con el correo cuando no es el propio usuario.
//!
//! Un **cliente** es cualquier cosa que usa el correo a través de las
//! herramientas de [`crate::agent`]: un agente externo (por la línea de
//! órdenes o el servidor MCP), una View o el asistente de la propia
//! aplicación. Todos pasan por el mismo modelo:
//!
//! - un **nivel**, que dice hasta dónde puede llegar;
//! - un **alcance**, que dice sobre qué cuentas y carpetas;
//! - un **registro** de todo lo que hace;
//! - y una **confirmación** del usuario, en la aplicación, para enviar y borrar.
//!
//! Los permisos se comprueban aquí, en el núcleo, y no en cada cliente.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::store::{Result, Store, StoreError};

/// Hasta dónde puede llegar un cliente. Cada nivel incluye los anteriores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Buscar y leer.
    Read,
    /// Además, dejar borradores.
    Drafts,
    /// Además, lo que se puede deshacer: archivar, mover, marcar.
    Reversible,
    /// Además, pedir que se envíe o se borre. El usuario lo confirma cada vez.
    Send,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Drafts => "drafts",
            Self::Reversible => "reversible",
            Self::Send => "send",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Read, Self::Drafts, Self::Reversible, Self::Send]
            .into_iter()
            .find(|level| level.as_str() == value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    /// Un programa de fuera, con su clave.
    Agent,
    /// Una View instalada.
    View,
    /// El asistente de la aplicación («Preguntar al buzón»).
    Assistant,
}

impl ClientKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::View => "view",
            Self::Assistant => "assistant",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "view" => Self::View,
            "assistant" => Self::Assistant,
            _ => Self::Agent,
        }
    }
}

/// Sobre qué correo puede actuar un cliente.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Scope {
    /// Cuentas permitidas; `None` son todas.
    pub accounts: Option<Vec<String>>,
    /// Carpetas permitidas; `None` son todas las de esas cuentas.
    pub folders: Option<Vec<i64>>,
    /// Carpetas que nunca ve, aunque lo anterior las incluya.
    pub denied_folders: Vec<i64>,
    /// Remitentes o dominios cuyo correo nunca ve.
    pub denied_senders: Vec<String>,
}

impl Scope {
    pub fn allows_account(&self, account_id: &str) -> bool {
        self.accounts
            .as_ref()
            .is_none_or(|accounts| accounts.iter().any(|id| id == account_id))
    }

    pub fn allows_folder(&self, folder_id: i64) -> bool {
        !self.denied_folders.contains(&folder_id)
            && self
                .folders
                .as_ref()
                .is_none_or(|folders| folders.contains(&folder_id))
    }

    pub fn allows_sender(&self, email: &str) -> bool {
        let email = email.trim().to_lowercase();
        let domain = email.rsplit_once('@').map_or("", |(_, domain)| domain);
        !self.denied_senders.iter().any(|entry| {
            let entry = entry.trim().trim_start_matches('@').to_lowercase();
            !entry.is_empty()
                && (entry == email || entry == domain || domain.ends_with(&format!(".{entry}")))
        })
    }
}

/// Un cliente con sus permisos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    /// Identificador guardado; `None` para el asistente, que no se guarda.
    pub id: Option<i64>,
    pub name: String,
    pub kind: ClientKind,
    pub level: Level,
    pub scope: Scope,
    pub created_at: i64,
    pub last_seen: Option<i64>,
    pub revoked: bool,
}

impl Client {
    /// El asistente de la aplicación, con el alcance que se le indique.
    pub fn assistant(level: Level, scope: Scope) -> Self {
        Self {
            id: None,
            name: "Asistente de Cuelebre".to_owned(),
            kind: ClientKind::Assistant,
            level,
            scope,
            created_at: 0,
            last_seen: None,
            revoked: false,
        }
    }
}

/// Una línea del registro de lo que hacen los clientes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: i64,
    pub at: i64,
    pub client_id: Option<i64>,
    pub client: String,
    pub action: String,
    pub detail: String,
    /// `ok`, `denied`, `pending`, `error`, `approved` o `rejected`.
    pub outcome: String,
}

/// Algo que un cliente ha pedido y espera a que el usuario lo confirme.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: i64,
    pub at: i64,
    pub client_id: Option<i64>,
    pub client: String,
    pub action: String,
    /// Qué se pide, dicho para el usuario.
    pub summary: String,
    pub payload: serde_json::Value,
    /// `pending`, `approved` o `rejected`.
    pub state: String,
}

/// Cuántas peticiones puede hacer un cliente en un minuto.
pub const CALLS_PER_MINUTE: u32 = 120;
/// Y cuántas de ellas pueden cambiar algo.
pub const CHANGES_PER_MINUTE: u32 = 30;
/// Peticiones de confirmación que un cliente puede tener esperando a la vez.
pub const MAX_PENDING: u32 = 10;

const CLIENT_COLUMNS: &str =
    "id, name, kind, level, accounts, folders, created_at, last_seen, revoked";

fn client_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Client> {
    let accounts: Option<String> = row.get(4)?;
    let folders: Option<String> = row.get(5)?;
    Ok(Client {
        id: Some(row.get(0)?),
        name: row.get(1)?,
        kind: ClientKind::parse(&row.get::<_, String>(2)?),
        level: Level::parse(&row.get::<_, String>(3)?).unwrap_or(Level::Read),
        scope: Scope {
            accounts: accounts.and_then(|json| serde_json::from_str(&json).ok()),
            folders: folders.and_then(|json| serde_json::from_str(&json).ok()),
            ..Scope::default()
        },
        created_at: row.get(6)?,
        last_seen: row.get(7)?,
        revoked: row.get(8)?,
    })
}

fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Una clave nueva. Solo se enseña al crearla: se guarda su huella.
fn new_token() -> Result<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|error| {
        StoreError::Invalid(format!("no hay azar para crear la clave: {error}"))
    })?;
    Ok(format!(
        "cue_{}",
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    ))
}

impl Store {
    /// Da de alta un cliente y devuelve su clave, que no se puede volver a ver.
    pub fn create_client(
        &self,
        name: &str,
        kind: ClientKind,
        level: Level,
        scope: &Scope,
    ) -> Result<(Client, String)> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::Invalid(
                "el cliente necesita un nombre".to_owned(),
            ));
        }
        let token = new_token()?;
        self.conn.execute(
            "INSERT INTO client (name, kind, level, accounts, folders, token_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                name,
                kind.as_str(),
                level.as_str(),
                scope
                    .accounts
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                scope
                    .folders
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                hash(&token),
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        let client = self
            .client(id)?
            .ok_or(StoreError::Invalid("cliente perdido".to_owned()))?;
        self.audit(
            &client,
            "client.create",
            &format!("nivel {}", level.as_str()),
            "ok",
        )?;
        Ok((client, token))
    }

    pub fn client(&self, id: i64) -> Result<Option<Client>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {CLIENT_COLUMNS} FROM client WHERE id = ?1"),
                [id],
                client_from_row,
            )
            .optional()?)
    }

    /// Clientes dados de alta, del más reciente al más antiguo.
    pub fn clients(&self) -> Result<Vec<Client>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {CLIENT_COLUMNS} FROM client ORDER BY id DESC"
        ))?;
        let rows = statement.query_map([], client_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// El cliente de una clave, si existe y no está revocado. Apunta que se ha visto.
    pub fn client_by_token(&self, token: &str) -> Result<Option<Client>> {
        let found = self
            .conn
            .query_row(
                &format!(
                    "SELECT {CLIENT_COLUMNS} FROM client WHERE token_hash = ?1 AND revoked = 0"
                ),
                [hash(token.trim())],
                client_from_row,
            )
            .optional()?;
        if let Some(client) = &found {
            self.conn.execute(
                "UPDATE client SET last_seen = unixepoch() WHERE id = ?1",
                [client.id],
            )?;
        }
        Ok(found)
    }

    /// Cambia el nivel y el alcance de un cliente.
    pub fn update_client(&self, id: i64, level: Level, scope: &Scope) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE client SET level = ?2, accounts = ?3, folders = ?4 WHERE id = ?1",
            params![
                id,
                level.as_str(),
                scope
                    .accounts
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                scope
                    .folders
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
            ],
        )?;
        if let Some(client) = self.client(id)? {
            self.audit(
                &client,
                "client.update",
                &format!("nivel {}", level.as_str()),
                "ok",
            )?;
        }
        Ok(changed > 0)
    }

    /// Deja a un cliente sin acceso: su clave ya no vale y lo que tuviera
    /// pendiente de confirmar se rechaza.
    pub fn revoke_client(&self, id: i64) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE client SET revoked = 1 WHERE id = ?1 AND revoked = 0",
            [id],
        )?;
        self.conn.execute(
            "UPDATE approval SET state = 'rejected', resolved_at = unixepoch()
             WHERE client_id = ?1 AND state = 'pending'",
            [id],
        )?;
        if let Some(client) = self.client(id)? {
            self.audit(&client, "client.revoke", "", "ok")?;
        }
        Ok(changed > 0)
    }

    /// Apunta algo que ha hecho o intentado un cliente.
    pub fn audit(&self, client: &Client, action: &str, detail: &str, outcome: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO audit (client_id, client, action, detail, outcome)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![client.id, client.name, action, detail, outcome],
        )?;
        Ok(())
    }

    /// Lo último del registro, de lo más reciente a lo más antiguo.
    pub fn audit_log(&self, client_id: Option<i64>, limit: u32) -> Result<Vec<AuditEntry>> {
        let mut statement = self.conn.prepare(
            "SELECT id, at, client_id, client, action, detail, outcome FROM audit
             WHERE ?1 IS NULL OR client_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![client_id, limit], |row| {
            Ok(AuditEntry {
                id: row.get(0)?,
                at: row.get(1)?,
                client_id: row.get(2)?,
                client: row.get(3)?,
                action: row.get(4)?,
                detail: row.get(5)?,
                outcome: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Borra del registro lo anterior a un momento dado.
    pub fn prune_audit(&self, before: i64) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM audit WHERE at < ?1", [before])?)
    }

    /// Cuántas peticiones lleva un cliente en el último minuto: todas, y las
    /// que cambian algo.
    pub fn recent_calls(&self, client: &Client) -> Result<(u32, u32)> {
        Ok(self.conn.query_row(
            "SELECT count(*), coalesce(sum(action IN
                 ('create_draft', 'send_draft', 'archive', 'move', 'mark', 'trash')), 0)
             FROM audit
             WHERE at >= unixepoch() - 60 AND client = ?2
               AND ((?1 IS NULL AND client_id IS NULL) OR client_id = ?1)",
            params![client.id, client.name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    /// Deja algo a la espera de que el usuario lo confirme.
    pub fn request_approval(
        &self,
        client: &Client,
        action: &str,
        summary: &str,
        payload: &serde_json::Value,
    ) -> Result<i64> {
        let pending: u32 = self.conn.query_row(
            "SELECT count(*) FROM approval WHERE state = 'pending' AND client = ?2
               AND ((?1 IS NULL AND client_id IS NULL) OR client_id = ?1)",
            params![client.id, client.name],
            |row| row.get(0),
        )?;
        if pending >= MAX_PENDING {
            return Err(StoreError::Invalid(
                "hay demasiadas peticiones esperando a que el usuario las confirme".to_owned(),
            ));
        }
        self.conn.execute(
            "INSERT INTO approval (client_id, client, action, summary, payload)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![client.id, client.name, action, summary, payload.to_string()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    fn approval_where(&self, condition: &str, id: Option<i64>) -> Result<Vec<Approval>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT id, at, client_id, client, action, summary, payload, state FROM approval
             WHERE {condition} ORDER BY id"
        ))?;
        let rows = statement.query_map(params![id], |row| {
            Ok(Approval {
                id: row.get(0)?,
                at: row.get(1)?,
                client_id: row.get(2)?,
                client: row.get(3)?,
                action: row.get(4)?,
                summary: row.get(5)?,
                payload: serde_json::from_str(&row.get::<_, String>(6)?).unwrap_or_default(),
                state: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Lo que espera confirmación, de lo más antiguo a lo más reciente.
    pub fn pending_approvals(&self) -> Result<Vec<Approval>> {
        self.approval_where("state = 'pending' AND ?1 IS NULL", None)
    }

    pub fn approval(&self, id: i64) -> Result<Option<Approval>> {
        Ok(self.approval_where("id = ?1", Some(id))?.pop())
    }

    /// Confirma o rechaza una petición. Devuelve la petición si estaba
    /// pendiente; `None` si ya se había resuelto, para no ejecutarla dos veces.
    pub fn resolve_approval(&self, id: i64, approve: bool) -> Result<Option<Approval>> {
        let state = if approve { "approved" } else { "rejected" };
        let changed = self.conn.execute(
            "UPDATE approval SET state = ?2, resolved_at = unixepoch()
             WHERE id = ?1 AND state = 'pending'",
            params![id, state],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        let approval = self.approval(id)?;
        if let Some(approval) = &approval {
            self.conn.execute(
                "INSERT INTO audit (client_id, client, action, detail, outcome)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    approval.client_id,
                    approval.client,
                    approval.action,
                    approval.summary,
                    state
                ],
            )?;
        }
        Ok(approval)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_opens_only_while_its_client_is_not_revoked() {
        let store = Store::open_in_memory().unwrap();
        let scope = Scope {
            accounts: Some(vec!["a".into()]),
            folders: Some(vec![3, 4]),
            ..Scope::default()
        };
        let (client, token) = store
            .create_client(" Claude Code ", ClientKind::Agent, Level::Drafts, &scope)
            .unwrap();
        assert!(token.starts_with("cue_") && token.len() == 52);
        assert_eq!(client.name, "Claude Code");
        // La clave no está en ninguna parte de la base de datos.
        let stored: String = store
            .conn
            .query_row("SELECT token_hash FROM client", [], |row| row.get(0))
            .unwrap();
        assert!(!stored.contains(&token[4..]));

        let found = store
            .client_by_token(&format!(" {token}\n"))
            .unwrap()
            .unwrap();
        assert_eq!(found.scope, scope);
        assert_eq!(found.level, Level::Drafts);
        assert!(found.last_seen.is_none());
        assert!(
            store
                .client(client.id.unwrap())
                .unwrap()
                .unwrap()
                .last_seen
                .is_some()
        );
        assert!(store.client_by_token("cue_otra").unwrap().is_none());

        assert!(
            store
                .update_client(client.id.unwrap(), Level::Send, &Scope::default())
                .unwrap()
        );
        let found = store.client_by_token(&token).unwrap().unwrap();
        assert_eq!(
            (found.level, found.scope.accounts.clone()),
            (Level::Send, None)
        );

        store
            .request_approval(&found, "trash", "Borrar un hilo", &serde_json::json!({}))
            .unwrap();
        assert!(store.revoke_client(client.id.unwrap()).unwrap());
        assert!(store.client_by_token(&token).unwrap().is_none());
        assert!(store.pending_approvals().unwrap().is_empty());
        assert!(
            store
                .create_client("  ", ClientKind::Agent, Level::Read, &scope)
                .is_err()
        );
        let actions: Vec<String> = store
            .audit_log(None, 10)
            .unwrap()
            .into_iter()
            .map(|e| e.action)
            .collect();
        assert_eq!(actions, ["client.revoke", "client.update", "client.create"]);
    }

    #[test]
    fn levels_are_ordered_and_scopes_exclude() {
        assert!(
            Level::Read < Level::Drafts
                && Level::Drafts < Level::Reversible
                && Level::Reversible < Level::Send
        );
        assert_eq!(Level::parse("send"), Some(Level::Send));
        assert_eq!(Level::parse("todo"), None);
        let scope = Scope {
            accounts: Some(vec!["a".into()]),
            folders: None,
            denied_folders: vec![9],
            denied_senders: vec!["banco.example".into()],
        };
        assert!(scope.allows_account("a") && !scope.allows_account("b"));
        assert!(scope.allows_folder(1) && !scope.allows_folder(9));
        assert!(scope.allows_sender("ana@cuelebre.test"));
        assert!(
            !scope.allows_sender("Avisos@Banco.Example")
                && !scope.allows_sender("x@m.banco.example")
        );
        assert!(Scope::default().allows_account("x") && Scope::default().allows_folder(9));
    }

    #[test]
    fn an_approval_is_resolved_only_once_and_waiting_ones_are_capped() {
        let store = Store::open_in_memory().unwrap();
        let client = Client::assistant(Level::Send, Scope::default());
        let id = store
            .request_approval(
                &client,
                "send_draft",
                "Enviar a luis@cuelebre.test",
                &serde_json::json!({"draft": 4}),
            )
            .unwrap();
        assert_eq!(store.pending_approvals().unwrap()[0].payload["draft"], 4);
        let approved = store.resolve_approval(id, true).unwrap().unwrap();
        assert_eq!(approved.state, "approved");
        assert!(store.resolve_approval(id, true).unwrap().is_none());
        assert!(store.resolve_approval(id, false).unwrap().is_none());
        assert_eq!(store.audit_log(None, 5).unwrap()[0].outcome, "approved");
        for _ in 0..MAX_PENDING {
            store
                .request_approval(&client, "trash", "x", &serde_json::json!({}))
                .unwrap();
        }
        assert!(
            store
                .request_approval(&client, "trash", "x", &serde_json::json!({}))
                .is_err()
        );
    }
}
