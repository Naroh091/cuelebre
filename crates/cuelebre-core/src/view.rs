// SPDX-License-Identifier: GPL-3.0-only

//! Views: mini-aplicaciones sobre el correo del usuario.
//!
//! Una View es un manifiesto y un documento HTML. Se ejecuta aislada y lo
//! único que puede hacer con el correo es llamar a [`call`], que comprueba
//! en cada llamada lo que el usuario le ha concedido. Por debajo usa las
//! mismas herramientas que los agentes ([`crate::agent`]), con un cliente de
//! tipo View: un solo modelo de permisos y un solo registro para todos.
//!
//! El manifiesto dice lo que la View *pide*; lo que *puede* es lo que el
//! usuario ha aprobado, que nunca es más de lo que pide.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::{self, Outcome, ToolError, ToolResult};
use crate::permit::{Client, ClientKind, Level, Scope};
use crate::store::{Result, Store, StoreError};

/// Versión de la API de datos que entiende esta versión de Cuelebre.
pub const API_VERSION: u32 = 1;
/// Tamaño máximo del documento de una View.
pub const MAX_SOURCE: usize = 512 * 1024;
/// Lo que puede ocupar, como mucho, la conversación guardada con el constructor.
pub const MAX_CHAT: usize = 256 * 1024;
const MAX_VALUE: usize = 64 * 1024;
const MAX_KEYS: i64 = 500;
const MAX_REVISIONS: i64 = 30;

/// Dónde se enseña una View.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    /// Ocupa la zona de trabajo, como una bandeja.
    #[default]
    Page,
    /// Va junto a la conversación abierta, y sabe cuál es.
    Panel,
}

/// Lo que una View puede pedir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    /// Leer el texto de los mensajes y sus adjuntos. Sin él solo ve quién
    /// escribe, cuándo y el asunto.
    Bodies,
    /// Archivar, mover, marcar y dejar borradores.
    Modify,
    /// Usar el modelo de IA del usuario.
    Ai,
    /// Conectarse a los servidores que declara.
    Network,
}

/// Lo que el usuario puede conceder. Es lo mismo que se pide, más el permiso
/// aparte para que la IA sea un servicio de fuera del equipo.
pub const GRANTS: &[&str] = &["bodies", "modify", "ai", "ai-remote", "network"];

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Manifest {
    pub name: String,
    pub description: String,
    pub placement: Placement,
    pub permissions: Vec<Permission>,
    /// Servidores a los que quiere conectarse, por nombre: `api.ejemplo.com`
    /// o `*.ejemplo.com`. Siempre por HTTPS.
    pub hosts: Vec<String>,
    /// Versión de la API de datos para la que está escrita.
    pub api: u32,
}

fn invalid(message: impl Into<String>) -> StoreError {
    StoreError::Invalid(message.into())
}

/// Verdadero si es un nombre de servidor, sin esquema, ruta ni puerto.
fn is_host(host: &str) -> bool {
    let name = host.strip_prefix("*.").unwrap_or(host);
    !name.is_empty()
        && name.len() <= 253
        && name.contains('.')
        && name.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

impl Manifest {
    /// Comprueba el manifiesto y lo deja en su forma canónica.
    pub fn checked(mut self) -> Result<Self> {
        self.name = self.name.trim().chars().take(60).collect();
        if self.name.is_empty() {
            return Err(invalid("la View necesita un nombre"));
        }
        self.description = self.description.trim().chars().take(300).collect();
        if self.api == 0 {
            self.api = API_VERSION;
        }
        if self.api > API_VERSION {
            return Err(invalid(format!(
                "esta View pide la versión {} de la API y esta versión de Cuelebre llega a la {API_VERSION}",
                self.api
            )));
        }
        self.permissions.dedup();
        self.hosts = self
            .hosts
            .iter()
            .map(|host| host.trim().to_ascii_lowercase())
            .collect();
        if let Some(bad) = self.hosts.iter().find(|host| !is_host(host)) {
            return Err(invalid(format!(
                "«{bad}» no es un nombre de servidor: escribe solo el nombre, como api.ejemplo.com"
            )));
        }
        if self.hosts.len() > 10 {
            return Err(invalid(
                "una View puede declarar diez servidores como mucho",
            ));
        }
        if !self.hosts.is_empty() && !self.permissions.contains(&Permission::Network) {
            self.permissions.push(Permission::Network);
        }
        Ok(self)
    }

    /// Lo que el usuario puede llegar a conceder a una View con este manifiesto.
    pub fn grantable(&self) -> Vec<&'static str> {
        let asks = |permission| self.permissions.contains(&permission);
        GRANTS
            .iter()
            .copied()
            .filter(|grant| match *grant {
                "bodies" => asks(Permission::Bodies),
                "modify" => asks(Permission::Modify),
                "ai" | "ai-remote" => asks(Permission::Ai),
                "network" => asks(Permission::Network) && !self.hosts.is_empty(),
                _ => false,
            })
            .collect()
    }
}

/// Una View instalada.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub id: i64,
    pub manifest: Manifest,
    /// De dónde salió: `own`, `template:<clave>` o `imported`.
    pub origin: String,
    /// Lo concedido por el usuario.
    pub granted: Vec<String>,
    pub pinned: bool,
    /// Texto corto que la View enseña junto a su nombre.
    pub badge: Option<String>,
    #[serde(skip)]
    pub client_id: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    /// Cambia con cada versión guardada: sirve para recargarla.
    pub revision: i64,
}

impl View {
    pub fn has(&self, grant: &str) -> bool {
        self.granted.iter().any(|granted| granted == grant)
    }

    fn level(&self) -> Level {
        if self.has("modify") {
            Level::Reversible
        } else {
            Level::Read
        }
    }
}

/// Una versión guardada de una View.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Revision {
    pub id: i64,
    pub at: i64,
    pub note: String,
}

const COLUMNS: &str = "v.id, v.manifest, v.origin, v.granted, v.pinned, v.badge, v.client_id, \
    v.created_at, v.updated_at, \
    coalesce((SELECT max(r.id) FROM view_revision r WHERE r.view_id = v.id), 0)";

fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<View> {
    let manifest: String = row.get(1)?;
    let granted: String = row.get(3)?;
    Ok(View {
        id: row.get(0)?,
        manifest: serde_json::from_str(&manifest).unwrap_or_default(),
        origin: row.get(2)?,
        granted: serde_json::from_str(&granted).unwrap_or_default(),
        pinned: row.get(4)?,
        badge: row.get(5)?,
        client_id: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        revision: row.get(9)?,
    })
}

fn check_source(source: &str) -> Result<()> {
    if source.trim().is_empty() {
        return Err(invalid("la View está vacía"));
    }
    if source.len() > MAX_SOURCE {
        return Err(invalid("la View es demasiado grande (más de 512 KB)"));
    }
    Ok(())
}

impl Store {
    pub fn views(&self) -> Result<Vec<View>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM view v ORDER BY v.pinned DESC, v.id"
        ))?;
        let rows = statement.query_map([], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn view(&self, id: i64) -> Result<Option<View>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM view v WHERE v.id = ?1"),
                [id],
                from_row,
            )
            .optional()?)
    }

    /// Lo hablado con el constructor al hacer esta View, en JSON.
    pub fn view_chat(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT chat FROM view WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?)
    }

    /// Guarda lo hablado con el constructor. Lo que no quepa, no se guarda.
    pub fn set_view_chat(&self, id: i64, chat: &str) -> Result<bool> {
        if chat.len() > MAX_CHAT {
            return Ok(false);
        }
        self.conn
            .execute("UPDATE view SET chat = ?2 WHERE id = ?1", params![id, chat])?;
        Ok(true)
    }

    /// El documento de una View: el vigente, o el de una versión concreta.
    pub fn view_source(&self, id: i64, revision: Option<i64>) -> Result<Option<String>> {
        Ok(match revision {
            Some(revision) => self
                .conn
                .query_row(
                    "SELECT source FROM view_revision WHERE id = ?1 AND view_id = ?2",
                    [revision, id],
                    |row| row.get(0),
                )
                .optional()?,
            None => self
                .conn
                .query_row("SELECT source FROM view WHERE id = ?1", [id], |row| {
                    row.get(0)
                })
                .optional()?,
        })
    }

    /// Instala una View. Empieza sin nada concedido.
    pub fn create_view(&mut self, manifest: Manifest, source: &str, origin: &str) -> Result<View> {
        let manifest = manifest.checked()?;
        check_source(source)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO view (manifest, source, origin) VALUES (?1, ?2, ?3)",
            params![serde_json::to_string(&manifest)?, source, origin],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO view_revision (view_id, manifest, source, note) VALUES (?1, ?2, ?3, ?4)",
            params![
                id,
                serde_json::to_string(&manifest)?,
                source,
                "Primera versión"
            ],
        )?;
        tx.commit()?;
        let (client, _) = self.create_client(
            &format!("View: {}", manifest.name),
            ClientKind::View,
            Level::Read,
            &Scope::default(),
        )?;
        self.conn.execute(
            "UPDATE view SET client_id = ?2 WHERE id = ?1",
            params![id, client.id],
        )?;
        self.view(id)?.ok_or_else(|| invalid("View perdida"))
    }

    /// Guarda una versión nueva. Lo concedido se conserva solo en lo que la
    /// versión nueva sigue pidiendo: lo que pida de más queda sin conceder.
    pub fn update_view(
        &mut self,
        id: i64,
        manifest: Manifest,
        source: &str,
        note: &str,
    ) -> Result<View> {
        let manifest = manifest.checked()?;
        check_source(source)?;
        let before = self
            .view(id)?
            .ok_or_else(|| invalid("esa View ya no existe"))?;
        let grantable = manifest.grantable();
        // Un servidor nuevo es una petición nueva: hay que volver a aprobar la red.
        let same_hosts = manifest
            .hosts
            .iter()
            .all(|host| before.manifest.hosts.contains(host));
        let granted: Vec<&String> = before
            .granted
            .iter()
            .filter(|grant| grantable.contains(&grant.as_str()))
            .filter(|grant| same_hosts || grant.as_str() != "network")
            .collect();
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE view SET manifest = ?2, source = ?3, granted = ?4, updated_at = unixepoch()
             WHERE id = ?1",
            params![
                id,
                serde_json::to_string(&manifest)?,
                source,
                serde_json::to_string(&granted)?
            ],
        )?;
        tx.execute(
            "INSERT INTO view_revision (view_id, manifest, source, note) VALUES (?1, ?2, ?3, ?4)",
            params![id, serde_json::to_string(&manifest)?, source, note.trim()],
        )?;
        tx.execute(
            "DELETE FROM view_revision WHERE view_id = ?1 AND id NOT IN
                (SELECT id FROM view_revision WHERE view_id = ?1 ORDER BY id DESC LIMIT ?2)",
            params![id, MAX_REVISIONS],
        )?;
        tx.commit()?;
        self.sync_view_client(id)
    }

    /// Pone el nivel del cliente de la View de acuerdo con lo concedido.
    fn sync_view_client(&mut self, id: i64) -> Result<View> {
        let view = self
            .view(id)?
            .ok_or_else(|| invalid("esa View ya no existe"))?;
        if let Some(client) = view.client_id {
            self.update_client(client, view.level(), &Scope::default())?;
        }
        Ok(view)
    }

    pub fn view_revisions(&self, id: i64) -> Result<Vec<Revision>> {
        let mut statement = self.conn.prepare(
            "SELECT id, at, note FROM view_revision WHERE view_id = ?1 ORDER BY id DESC",
        )?;
        let rows = statement.query_map([id], |row| {
            Ok(Revision {
                id: row.get(0)?,
                at: row.get(1)?,
                note: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Vuelve a una versión anterior, guardándola como la más reciente.
    pub fn restore_view(&mut self, id: i64, revision: i64) -> Result<View> {
        let (manifest, source): (String, String) = self
            .conn
            .query_row(
                "SELECT manifest, source FROM view_revision WHERE id = ?1 AND view_id = ?2",
                [revision, id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| invalid("esa versión ya no existe"))?;
        let manifest: Manifest = serde_json::from_str(&manifest)?;
        self.update_view(id, manifest, &source, "Vuelta a una versión anterior")
    }

    /// Cambia lo concedido a una View. Lo que no pide se ignora.
    pub fn grant_view(&mut self, id: i64, grants: &[String]) -> Result<View> {
        let view = self
            .view(id)?
            .ok_or_else(|| invalid("esa View ya no existe"))?;
        let grantable = view.manifest.grantable();
        let granted: Vec<&str> = grantable
            .into_iter()
            .filter(|grant| grants.iter().any(|asked| asked == grant))
            // La IA de fuera no tiene sentido sin la IA.
            .filter(|grant| *grant != "ai-remote" || grants.iter().any(|asked| asked == "ai"))
            .collect();
        self.conn.execute(
            "UPDATE view SET granted = ?2 WHERE id = ?1",
            params![id, serde_json::to_string(&granted)?],
        )?;
        let view = self.sync_view_client(id)?;
        if let Some(client) = view
            .client_id
            .and_then(|client| self.client(client).ok().flatten())
        {
            self.audit(&client, "view.grant", &granted.join(", "), "ok")?;
        }
        Ok(view)
    }

    pub fn pin_view(&self, id: i64, pinned: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE view SET pinned = ?2 WHERE id = ?1",
            params![id, pinned],
        )?;
        Ok(())
    }

    /// Borra una View, con sus versiones y sus datos, y retira su cliente.
    pub fn delete_view(&mut self, id: i64) -> Result<()> {
        if let Some(view) = self.view(id)? {
            if let Some(client) = view.client_id {
                self.revoke_client(client)?;
            }
            self.conn.execute("DELETE FROM view WHERE id = ?1", [id])?;
        }
        Ok(())
    }

    fn view_client(&self, view: &View) -> ToolResult<Client> {
        view.client_id
            .and_then(|id| self.client(id).ok().flatten())
            .filter(|client| !client.revoked)
            .ok_or_else(|| ToolError::Denied("la View no está bien instalada".to_owned()))
    }
}

/// Quita de unas filas de hilos lo que sale del texto de los mensajes.
fn without_bodies(mut value: Value) -> Value {
    for row in value.as_array_mut().into_iter().flatten() {
        if let Some(row) = row.as_object_mut() {
            row.remove("snippet");
            row.remove("excerpt");
        }
    }
    value
}

fn done(value: Value) -> ToolResult<Outcome> {
    Ok(Outcome::Done {
        value,
        touched: Vec::new(),
    })
}

fn key_of(params: &Value) -> ToolResult<&str> {
    params["key"]
        .as_str()
        .filter(|key| !key.is_empty() && key.len() <= 200)
        .ok_or_else(|| ToolError::Invalid("falta `key`, o es demasiado larga".to_owned()))
}

/// Recuentos de mensajes de una cuenta, agrupados por remitente o por día.
fn counts(store: &Store, client: &Client, params: &Value) -> ToolResult<Value> {
    let account = params["account"]
        .as_str()
        .filter(|id| client.scope.allows_account(id))
        .ok_or_else(|| ToolError::Invalid("falta `account`".to_owned()))?;
    let (group, order) = match params["by"].as_str() {
        Some("sender") => (
            "lower(coalesce(json_extract(m.from_json, '$[0].email'), ''))",
            "2 DESC",
        ),
        Some("day") => ("date(m.date, 'unixepoch', 'localtime')", "1 DESC"),
        _ => {
            return Err(ToolError::Invalid(
                "`by` tiene que ser sender o day".to_owned(),
            ));
        }
    };
    let folder = params["folder"].as_i64();
    let since = params["since"].as_i64().unwrap_or(0);
    let limit = params["limit"].as_u64().unwrap_or(50).clamp(1, 200) as i64;
    let mut statement = store.conn.prepare(&format!(
        "SELECT {group}, count(DISTINCT m.stable_id), count(DISTINCT CASE WHEN m.seen = 0 THEN m.stable_id END),
                max(json_extract(m.from_json, '$[0].name')), max(m.date)
         FROM message m JOIN folder f ON f.id = m.folder_id
         WHERE m.account_id = ?1 AND m.draft = 0 AND m.date >= ?2
           AND (?3 IS NULL OR m.folder_id = ?3)
           AND (?3 IS NOT NULL OR f.role IS NULL OR f.role NOT IN ('trash', 'spam', 'drafts', 'sent'))
         GROUP BY 1 HAVING {group} <> '' ORDER BY {order} LIMIT ?4"
    )).map_err(StoreError::from)?;
    let by_sender = params["by"] == "sender";
    let rows = statement
        .query_map(params![account, since, folder, limit], |row| {
            let key: String = row.get(0)?;
            let mut out = json!({
                "key": key,
                "total": row.get::<_, i64>(1)?,
                "unread": row.get::<_, i64>(2)?,
                "last": row.get::<_, Option<i64>>(4)?,
            });
            if by_sender {
                out["name"] = json!(row.get::<_, Option<String>>(3)?);
            }
            Ok(out)
        })
        .map_err(StoreError::from)?
        .collect::<rusqlite::Result<Vec<Value>>>()
        .map_err(StoreError::from)?;
    Ok(json!(rows))
}

/// Los métodos de la API y el permiso que pide cada uno.
fn needs(method: &str) -> Option<Option<&'static str>> {
    Some(match method {
        "accounts" | "folders" | "threads" | "search" | "counts" | "contacts" | "data.get"
        | "data.set" | "data.delete" | "data.keys" | "badge" => None,
        "thread" | "attachment" => Some("bodies"),
        "archive" | "move" | "mark" | "draft" => Some("modify"),
        _ => return None,
    })
}

/// Atiende una llamada de una View a la API de datos.
///
/// `ai.*` y las acciones sobre la interfaz no pasan por aquí: las atiende la
/// aplicación, que es quien tiene el modelo y la ventana.
pub fn call(store: &mut Store, view_id: i64, method: &str, params: &Value) -> ToolResult<Outcome> {
    call_within(store, view_id, method, params, None)
}

/// Como [`call`], dejando ver solo el correo de `scope`. La aplicación lo usa
/// con las Views que tienen IA: no leen lo que el usuario ha apartado de ella.
pub fn call_within(
    store: &mut Store,
    view_id: i64,
    method: &str,
    params: &Value,
    scope: Option<Scope>,
) -> ToolResult<Outcome> {
    let view = store
        .view(view_id)?
        .ok_or_else(|| ToolError::NotFound("la View".to_owned()))?;
    let mut client = store.view_client(&view)?;
    if let Some(scope) = scope {
        client.scope = scope;
    }
    let Some(permission) = needs(method) else {
        return Err(ToolError::Invalid(format!("la API no tiene `{method}`")));
    };
    if let Some(permission) = permission.filter(|permission| !view.has(permission)) {
        store.audit(&client, &format!("view.{method}"), "", "denied")?;
        return Err(ToolError::Denied(format!(
            "la View no tiene el permiso «{permission}»"
        )));
    }
    let tool = |store: &mut Store, name: &str| agent::call(store, &client, name, params);
    match method {
        "accounts" => tool(store, "list_accounts"),
        "folders" => tool(store, "list_folders"),
        "threads" | "search" => {
            let name = if method == "search" {
                "search"
            } else {
                "list_threads"
            };
            match tool(store, name)? {
                Outcome::Done { value, touched } if !view.has("bodies") => Ok(Outcome::Done {
                    value: without_bodies(value),
                    touched,
                }),
                other => Ok(other),
            }
        }
        "thread" => tool(store, "read_thread"),
        "attachment" => tool(store, "read_attachment"),
        "archive" | "move" | "mark" => tool(store, method),
        "draft" => tool(store, "create_draft"),
        "counts" => {
            let value = counts(store, &client, params)?;
            store.audit(
                &client,
                "view.counts",
                params["by"].as_str().unwrap_or(""),
                "ok",
            )?;
            done(value)
        }
        "contacts" => {
            let query = params["query"].as_str().unwrap_or_default();
            let limit = params["limit"].as_u64().unwrap_or(10).clamp(1, 50) as u32;
            let now = store
                .conn
                .query_row("SELECT unixepoch()", [], |row| row.get(0))
                .map_err(StoreError::from)?;
            let found: Vec<Value> = store
                .suggest_addresses(query, now, limit)?
                .into_iter()
                .map(|address| json!({"name": address.name, "email": address.email}))
                .collect();
            store.audit(
                &client,
                "view.contacts",
                crate::clean::truncate(query, 80),
                "ok",
            )?;
            done(json!(found))
        }
        // Lo que sigue es del espacio privado de la View: no toca correo.
        "data.get" => {
            let value: Option<String> = store
                .conn
                .query_row(
                    "SELECT value FROM view_data WHERE view_id = ?1 AND key = ?2",
                    params![view_id, key_of(params)?],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            done(
                value
                    .and_then(|value| serde_json::from_str(&value).ok())
                    .unwrap_or(Value::Null),
            )
        }
        "data.set" => {
            let key = key_of(params)?;
            let value = params["value"].to_string();
            if value.len() > MAX_VALUE {
                return Err(ToolError::Invalid("el valor pasa de 64 KB".to_owned()));
            }
            let (keys, exists): (i64, bool) = store
                .conn
                .query_row(
                    "SELECT count(*), coalesce(max(key = ?2), 0) FROM view_data WHERE view_id = ?1",
                    params![view_id, key],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(StoreError::from)?;
            if keys >= MAX_KEYS && !exists {
                return Err(ToolError::Invalid(
                    "la View ya guarda 500 claves".to_owned(),
                ));
            }
            store
                .conn
                .execute(
                    "INSERT INTO view_data (view_id, key, value) VALUES (?1, ?2, ?3)
                     ON CONFLICT (view_id, key) DO UPDATE SET value = ?3",
                    params![view_id, key, value],
                )
                .map_err(StoreError::from)?;
            done(Value::Null)
        }
        "data.delete" => {
            store
                .conn
                .execute(
                    "DELETE FROM view_data WHERE view_id = ?1 AND key = ?2",
                    params![view_id, key_of(params)?],
                )
                .map_err(StoreError::from)?;
            done(Value::Null)
        }
        "data.keys" => {
            let mut statement = store
                .conn
                .prepare("SELECT key FROM view_data WHERE view_id = ?1 ORDER BY key")
                .map_err(StoreError::from)?;
            let keys = statement
                .query_map([view_id], |row| row.get::<_, String>(0))
                .map_err(StoreError::from)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(StoreError::from)?;
            done(json!(keys))
        }
        "badge" => {
            let text: Option<String> = params["text"]
                .as_str()
                .map(|text| text.trim().chars().take(4).collect::<String>())
                .filter(|text| !text.is_empty())
                .or_else(|| {
                    params["text"]
                        .as_i64()
                        .filter(|n| *n > 0)
                        .map(|n| n.min(9999).to_string())
                });
            store
                .conn
                .execute(
                    "UPDATE view SET badge = ?2 WHERE id = ?1",
                    params![view_id, text],
                )
                .map_err(StoreError::from)?;
            done(json!({"badge": text}))
        }
        _ => unreachable!("`needs` ya ha descartado los demás"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::RemoteState;
    use crate::{FolderRole, mime};

    const A: &str = "a";
    const PAGE: &str = "<h1>Hola</h1><script>cuelebre.call('accounts')</script>";

    fn mailbox() -> (Store, i64) {
        let mut store = Store::open_in_memory().unwrap();
        store.upsert_account(A, "ana@cuelebre.test", "Ana").unwrap();
        let inbox = store
            .upsert_folder(A, "INBOX", Some("/"), Some(FolderRole::Inbox), true)
            .unwrap();
        store
            .upsert_folder(A, "Archivo", Some("/"), Some(FolderRole::Archive), true)
            .unwrap();
        store
            .upsert_folder(A, "Borradores", Some("/"), Some(FolderRole::Drafts), true)
            .unwrap();
        for (uid, (from, subject)) in [
            ("Bea <bea@cuelebre.test>", "Plazos"),
            ("Bea <bea@cuelebre.test>", "Portada"),
            ("boletin@noticias.example", "Número 212"),
        ]
        .into_iter()
        .enumerate()
        {
            let raw = format!(
                "From: {from}\r\nTo: ana@cuelebre.test\r\nSubject: {subject}\r\n\
                 Date: Mon, 02 Mar 2026 10:00:00 +0000\r\nMessage-ID: <{uid}@v>\r\n\r\nEl texto secreto {uid}.\r\n"
            );
            let parsed = mime::parse(A, raw.as_bytes()).unwrap();
            let state = RemoteState {
                uid: uid as u32 + 1,
                size: 100,
                ..RemoteState::default()
            };
            store
                .upsert_message(A, inbox, &state, &parsed, true)
                .unwrap();
        }
        (store, inbox)
    }

    fn asking(permissions: &[Permission]) -> Manifest {
        Manifest {
            name: "Prueba".into(),
            permissions: permissions.to_vec(),
            ..Manifest::default()
        }
    }

    fn value(outcome: ToolResult<Outcome>) -> Value {
        match outcome.unwrap() {
            Outcome::Done { value, .. } => value,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_view_without_a_permission_cannot_use_what_needs_it() {
        let (mut store, _) = mailbox();
        let view = store
            .create_view(
                asking(&[Permission::Bodies, Permission::Modify]),
                PAGE,
                "own",
            )
            .unwrap();
        assert!(view.granted.is_empty());

        // Recién instalada ve quién, cuándo y de qué; nada del texto.
        let threads = value(call(&mut store, view.id, "threads", &json!({"account": A})));
        assert_eq!(threads.as_array().unwrap().len(), 3);
        assert!(threads[0].get("subject").is_some());
        assert!(threads.to_string().find("secreto").is_none(), "{threads}");
        let found = value(call(
            &mut store,
            view.id,
            "search",
            &json!({"query": "secreto"}),
        ));
        assert!(!found.to_string().contains("texto secreto"), "{found}");
        let thread = threads[0]["thread"].clone();
        for (method, params) in [
            ("thread", json!({"thread": thread})),
            ("attachment", json!({"message": 1, "index": 0})),
            ("archive", json!({"thread": thread})),
            ("mark", json!({"thread": thread, "read": true})),
            ("draft", json!({"account": A, "text": "Hola"})),
        ] {
            let refused = call(&mut store, view.id, method, &params);
            assert!(
                matches!(refused, Err(ToolError::Denied(_))),
                "{method}: {refused:?}"
            );
        }
        // Y lo que no existe no existe, se pida como se pida.
        for method in [
            "send_draft",
            "trash",
            "list_accounts",
            "ai.generate",
            "__proto__",
            "",
        ] {
            let refused = call(
                &mut store,
                view.id,
                method,
                &json!({"thread": thread, "draft": 1}),
            );
            assert!(
                matches!(refused, Err(ToolError::Invalid(_))),
                "{method}: {refused:?}"
            );
        }

        // Con el texto concedido se lee; con «modificar», se ordena.
        store.grant_view(view.id, &["bodies".into()]).unwrap();
        let read = value(call(
            &mut store,
            view.id,
            "thread",
            &json!({"thread": thread}),
        ));
        assert!(read.to_string().contains("texto secreto"));
        assert!(matches!(
            call(&mut store, view.id, "archive", &json!({"thread": thread})),
            Err(ToolError::Denied(_))
        ));
        store
            .grant_view(view.id, &["bodies".into(), "modify".into()])
            .unwrap();
        assert!(call(&mut store, view.id, "archive", &json!({"thread": thread})).is_ok());

        // Todo ha quedado apuntado a nombre de la View, también lo negado.
        let log = store.audit_log(view.client_id, 100).unwrap();
        assert!(log.iter().all(|entry| entry.client == "View: Prueba"));
        assert!(
            log.iter()
                .any(|entry| entry.action == "view.thread" && entry.outcome == "denied")
        );
        assert!(
            log.iter()
                .any(|entry| entry.action == "read_thread" && entry.outcome == "ok")
        );
        assert!(
            log.iter()
                .any(|entry| entry.action == "archive" && entry.outcome == "ok")
        );
    }

    #[test]
    fn what_is_granted_is_never_more_than_what_is_asked() {
        let (mut store, _) = mailbox();
        let view = store
            .create_view(asking(&[Permission::Ai]), PAGE, "imported")
            .unwrap();
        let all: Vec<String> = GRANTS.iter().map(|grant| (*grant).to_owned()).collect();
        let granted = store.grant_view(view.id, &all).unwrap().granted;
        assert_eq!(granted, ["ai", "ai-remote"]);
        assert_eq!(
            store
                .grant_view(view.id, &["ai-remote".into()])
                .unwrap()
                .granted,
            [""; 0]
        );

        // Una versión nueva que pide más no hereda nada de lo nuevo…
        store.grant_view(view.id, &all).unwrap();
        let mut wider = asking(&[Permission::Ai, Permission::Bodies, Permission::Network]);
        wider.hosts = vec!["api.ejemplo.com".into()];
        let updated = store
            .update_view(view.id, wider.clone(), PAGE, "Pide más")
            .unwrap();
        assert_eq!(updated.granted, ["ai", "ai-remote"]);
        // …y si cambia de servidores, la red se vuelve a preguntar.
        store.grant_view(view.id, &all).unwrap();
        wider.hosts = vec!["otro.example".into()];
        let moved = store
            .update_view(view.id, wider, PAGE, "Otro servidor")
            .unwrap();
        assert!(
            !moved.has("network") && moved.has("bodies"),
            "{:?}",
            moved.granted
        );
        // Una que pide menos lo pierde.
        let narrower = store
            .update_view(view.id, asking(&[]), PAGE, "Pide menos")
            .unwrap();
        assert!(narrower.granted.is_empty());
    }

    #[test]
    fn the_builder_conversation_stays_with_its_view() {
        let (mut store, _) = mailbox();
        let view = store.create_view(asking(&[]), PAGE, "own").unwrap();
        assert_eq!(store.view_chat(view.id).unwrap().as_deref(), Some("[]"));
        assert!(
            store
                .set_view_chat(view.id, r#"[{"q":"a","a":"b"}]"#)
                .unwrap()
        );
        assert!(
            !store
                .set_view_chat(view.id, &"x".repeat(MAX_CHAT + 1))
                .unwrap()
        );
        assert_eq!(
            store.view_chat(view.id).unwrap().as_deref(),
            Some(r#"[{"q":"a","a":"b"}]"#)
        );
        store.delete_view(view.id).unwrap();
        assert_eq!(store.view_chat(view.id).unwrap(), None);
    }

    #[test]
    fn manifests_are_checked() {
        let mut manifest = asking(&[]);
        manifest.hosts = vec!["API.Ejemplo.com".into(), "*.ejemplo.com".into()];
        let checked = manifest.clone().checked().unwrap();
        assert_eq!(checked.hosts, ["api.ejemplo.com", "*.ejemplo.com"]);
        assert!(checked.permissions.contains(&Permission::Network));
        assert_eq!(checked.api, API_VERSION);
        for bad in [
            "https://ejemplo.com",
            "ejemplo.com/ruta",
            "*",
            "ejemplo.com:8080",
            "a b.com",
            "localhost",
            "'self'",
            "*.*",
        ] {
            manifest.hosts = vec![bad.into()];
            assert!(manifest.clone().checked().is_err(), "{bad}");
        }
        assert!(Manifest::default().checked().is_err());
        let newer = Manifest {
            api: API_VERSION + 1,
            ..asking(&[])
        };
        assert!(newer.checked().is_err());
        let (mut store, _) = mailbox();
        assert!(store.create_view(asking(&[]), "  ", "own").is_err());
        assert!(
            store
                .create_view(asking(&[]), &"x".repeat(MAX_SOURCE + 1), "own")
                .is_err()
        );
    }

    #[test]
    fn each_view_keeps_its_own_data_and_versions() {
        let (mut store, _) = mailbox();
        let one = store.create_view(asking(&[]), PAGE, "own").unwrap();
        let two = store.create_view(asking(&[]), PAGE, "own").unwrap();
        call(
            &mut store,
            one.id,
            "data.set",
            &json!({"key": "columnas", "value": {"hecho": [1, 2]}}),
        )
        .unwrap();
        assert_eq!(
            value(call(
                &mut store,
                one.id,
                "data.get",
                &json!({"key": "columnas"})
            )),
            json!({"hecho": [1, 2]})
        );
        assert_eq!(
            value(call(
                &mut store,
                two.id,
                "data.get",
                &json!({"key": "columnas"})
            )),
            Value::Null
        );
        assert_eq!(
            value(call(&mut store, one.id, "data.keys", &json!({}))),
            json!(["columnas"])
        );
        let big = "x".repeat(MAX_VALUE);
        assert!(
            call(
                &mut store,
                one.id,
                "data.set",
                &json!({"key": "k", "value": big})
            )
            .is_err()
        );
        assert_eq!(
            value(call(&mut store, one.id, "badge", &json!({"text": 12})))["badge"],
            "12"
        );
        assert_eq!(
            store.view(one.id).unwrap().unwrap().badge.as_deref(),
            Some("12")
        );

        let counted = value(call(
            &mut store,
            one.id,
            "counts",
            &json!({"account": A, "by": "sender"}),
        ));
        assert_eq!(
            counted[0],
            json!({"key": "bea@cuelebre.test", "total": 2, "unread": 2, "name": "Bea", "last": 1_772_445_600})
        );

        // Versiones: se guardan, se vuelve atrás y se borran con la View.
        let second = store
            .update_view(one.id, asking(&[]), "<p>Dos</p>", "Cambio")
            .unwrap();
        assert!(second.revision > one.revision);
        let revisions = store.view_revisions(one.id).unwrap();
        assert_eq!(revisions.len(), 2);
        store.restore_view(one.id, revisions[1].id).unwrap();
        assert_eq!(
            store.view_source(one.id, None).unwrap().as_deref(),
            Some(PAGE)
        );
        assert_eq!(
            store
                .view_source(one.id, Some(revisions[0].id))
                .unwrap()
                .as_deref(),
            Some("<p>Dos</p>")
        );
        assert_eq!(
            store.view_source(two.id, Some(revisions[0].id)).unwrap(),
            None
        );

        store.delete_view(one.id).unwrap();
        assert!(matches!(
            call(&mut store, one.id, "accounts", &json!({})),
            Err(ToolError::NotFound(_))
        ));
        assert!(
            store
                .client(one.client_id.unwrap())
                .unwrap()
                .unwrap()
                .revoked
        );
        assert_eq!(
            value(call(&mut store, two.id, "data.keys", &json!({}))),
            json!([])
        );
    }
}
