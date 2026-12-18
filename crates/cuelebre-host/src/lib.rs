// SPDX-License-Identifier: GPL-3.0-only

//! Cómo hablan con Cuelebre los programas de fuera.
//!
//! Solo un proceso abre la base de datos: el anfitrión (ADR 0002), que es la
//! aplicación de escritorio mientras está abierta o `cuelebre daemon` si no.
//! La línea de órdenes y el servidor MCP son clientes suyos: se conectan a un
//! socket local y piden herramientas de [`cuelebre_core::agent`].
//!
//! El protocolo es JSON, un mensaje por línea, al estilo de JSON-RPC:
//!
//! ```text
//! → {"id":1,"method":"hello","params":{"token":"cue_…"}}
//! ← {"id":1,"result":{"client":"Hermes","level":"drafts","tools":[…]}}
//! → {"id":2,"method":"call","params":{"name":"search","args":{"query":"plazos"}}}
//! ← {"id":2,"result":{"status":"done","value":[…]}}
//! ← {"id":3,"error":{"code":"denied","message":"sin permiso: …"}}
//! ```
//!
//! Toda conexión empieza por `hello` con el testigo de un cliente dado de
//! alta por el usuario. Lo que ese cliente puede hacer lo decide el núcleo en
//! cada llamada: aquí no hay ninguna comprobación de permisos propia.

// Donde no hay socket local, la mitad de esto no se usa todavía.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

pub mod local;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use cuelebre_core::agent::{self, ToolError};
use cuelebre_core::permit::Client;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Variable de entorno con el testigo del cliente.
pub const TOKEN_ENV: &str = "CUELEBRE_TOKEN";
/// Variable de entorno con la ruta del socket, si no es la habitual.
pub const SOCKET_ENV: &str = "CUELEBRE_SOCKET";
/// Carpeta de datos de la aplicación (su identificador en `tauri.conf.json`).
const APP_DIR: &str = "app.cuelebre.desktop";
/// Una línea más larga que esto no es una petición razonable.
const MAX_LINE: usize = 1024 * 1024;

/// Lo que responde el anfitrión a una herramienta.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Done(Value),
    /// A la espera de que el usuario lo confirme en la aplicación.
    Pending {
        approval: i64,
        summary: String,
    },
}

impl Reply {
    fn to_json(&self) -> Value {
        match self {
            Self::Done(value) => json!({"status": "done", "value": value}),
            Self::Pending { approval, summary } => {
                json!({"status": "pending", "approval": approval, "summary": summary})
            }
        }
    }

    fn from_json(value: &Value) -> Option<Self> {
        match value["status"].as_str()? {
            "done" => Some(Self::Done(value["value"].clone())),
            "pending" => Some(Self::Pending {
                approval: value["approval"].as_i64()?,
                summary: value["summary"].as_str()?.to_owned(),
            }),
            _ => None,
        }
    }
}

/// Un fallo, tal como viaja.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct Failure {
    /// `unauthorized`, `denied`, `invalid`, `not_found`, `busy`, `unavailable` o `internal`.
    pub code: String,
    pub message: String,
}

impl Failure {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
        }
    }
}

impl From<ToolError> for Failure {
    fn from(error: ToolError) -> Self {
        let code = match &error {
            ToolError::Denied(_) => "denied",
            ToolError::Invalid(_) => "invalid",
            ToolError::NotFound(_) => "not_found",
            ToolError::Busy => "busy",
            ToolError::Store(_) => "internal",
        };
        Self::new(code, error.to_string())
    }
}

/// Lo que el anfitrión pone detrás del socket.
pub trait Backend: Send + Sync + 'static {
    /// El cliente de un testigo, si existe y no está revocado.
    fn authenticate(&self, token: &str) -> Option<Client>;
    /// Usa una herramienta en nombre de un cliente.
    fn call<'a>(
        &'a self,
        client: &'a Client,
        name: &'a str,
        args: &'a Value,
    ) -> Boxed<'a, Result<Reply, Failure>>;
}

/// Dónde está el socket: el de `CUELEBRE_SOCKET` o el de la carpeta de datos
/// de la aplicación.
pub fn socket_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(SOCKET_ENV) {
        return Some(PathBuf::from(path));
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let data = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        std::env::var_os("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from)
    };
    Some(data.join(APP_DIR).join("cuelebre.sock"))
}

/// El socket que corresponde a una base de datos: está a su lado.
pub fn socket_beside(database: &Path) -> PathBuf {
    database.with_file_name("cuelebre.sock")
}

fn tools_json(client: &Client) -> Value {
    agent::available(client)
        .into_iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "schema": tool.schema,
                "level": tool.level.as_str(),
            })
        })
        .collect()
}

/// Atiende una conexión hasta que se cierra.
async fn attend<S>(stream: S, backend: Arc<dyn Backend>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (reader, mut writer) = tokio::io::split(stream);
    let mut lines = BufReader::new(reader).lines();
    // El testigo con el que se presentó; se vuelve a comprobar en cada
    // llamada, para que revocarlo corte también las conexiones abiertas.
    let mut token: Option<String> = None;
    while let Ok(Some(line)) = lines.next_line().await {
        if line.len() > MAX_LINE {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(_) => break,
        };
        let id = request["id"].clone();
        let params = &request["params"];
        let result: Result<Value, Failure> = match request["method"].as_str() {
            Some("hello") => match params["token"]
                .as_str()
                .and_then(|t| backend.authenticate(t).map(|client| (t.to_owned(), client)))
            {
                Some((given, client)) => {
                    token = Some(given);
                    Ok(json!({
                        "client": client.name,
                        "level": client.level.as_str(),
                        "tools": tools_json(&client),
                    }))
                }
                None => Err(Failure::new(
                    "unauthorized",
                    "testigo desconocido o revocado; créalo en Preferencias › Agentes",
                )),
            },
            Some("call") => match token.as_deref().and_then(|t| backend.authenticate(t)) {
                Some(client) => {
                    let name = params["name"].as_str().unwrap_or_default();
                    backend
                        .call(&client, name, &params["args"])
                        .await
                        .map(|reply| reply.to_json())
                }
                None => Err(Failure::new("unauthorized", "preséntate antes con `hello`")),
            },
            _ => Err(Failure::new("invalid", "método desconocido")),
        };
        let response = match result {
            Ok(result) => json!({"id": id, "result": result}),
            Err(failure) => {
                json!({"id": id, "error": {"code": failure.code, "message": failure.message}})
            }
        };
        let mut out = response.to_string();
        out.push('\n');
        if writer.write_all(out.as_bytes()).await.is_err() {
            break;
        }
    }
}

/// El socket ya tiene dueño.
#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("ya hay un anfitrión de Cuelebre atendiendo en {0}")]
    Taken(PathBuf),
    #[error("no se pudo abrir el socket {0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("este sistema todavía no tiene socket local para agentes")]
    Unsupported,
}

/// Abre el socket y atiende a quien se conecte, para siempre. Falla enseguida
/// si otro proceso ya lo atiende.
#[cfg(unix)]
pub async fn serve(path: &Path, backend: Arc<dyn Backend>) -> Result<(), ServeError> {
    use std::os::unix::fs::PermissionsExt;
    use tokio::net::{UnixListener, UnixStream};

    let io = |error| ServeError::Io(path.to_owned(), error);
    if path.exists() {
        if UnixStream::connect(path).await.is_ok() {
            return Err(ServeError::Taken(path.to_owned()));
        }
        // Lo dejó un proceso que ya no está.
        std::fs::remove_file(path).map_err(io)?;
    }
    let listener = UnixListener::bind(path).map_err(io)?;
    // Solo para el propio usuario.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(io)?;
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(attend(stream, backend.clone()));
            }
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
        }
    }
}

#[cfg(not(unix))]
pub async fn serve(_path: &Path, _backend: Arc<dyn Backend>) -> Result<(), ServeError> {
    Err(ServeError::Unsupported)
}

/// Una herramienta, tal como la anuncia el anfitrión.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    pub schema: Value,
    /// El nivel de permiso que pide: `read`, `drafts`, `reversible` o `send`.
    pub level: String,
}

/// Fallo al hablar con el anfitrión.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error(
        "Cuelebre no está abierto. Abre la aplicación o arranca `cuelebre daemon`. (Socket: {0})"
    )]
    NoHost(PathBuf),
    #[error("se ha cortado la conexión con Cuelebre")]
    Closed,
    #[error(transparent)]
    Refused(#[from] Failure),
    #[error("este sistema todavía no tiene socket local para agentes")]
    Unsupported,
}

/// Una conexión con el anfitrión, ya presentada.
pub struct Connection {
    #[cfg(unix)]
    lines: tokio::io::Lines<BufReader<tokio::net::unix::OwnedReadHalf>>,
    #[cfg(unix)]
    writer: tokio::net::unix::OwnedWriteHalf,
    next_id: u64,
    /// Cómo se llama el cliente y hasta dónde llega.
    pub client: String,
    pub level: String,
    pub tools: Vec<ToolInfo>,
}

impl Connection {
    /// Se conecta al socket y se presenta con un testigo.
    #[cfg(unix)]
    pub async fn open(path: &Path, token: &str) -> Result<Self, ClientError> {
        let stream = tokio::net::UnixStream::connect(path)
            .await
            .map_err(|_| ClientError::NoHost(path.to_owned()))?;
        let (reader, writer) = stream.into_split();
        let mut connection = Self {
            lines: BufReader::new(reader).lines(),
            writer,
            next_id: 0,
            client: String::new(),
            level: String::new(),
            tools: Vec::new(),
        };
        let hello = connection.request("hello", json!({"token": token})).await?;
        connection.client = hello["client"].as_str().unwrap_or_default().to_owned();
        connection.level = hello["level"].as_str().unwrap_or_default().to_owned();
        connection.tools = hello["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|tool| ToolInfo {
                name: tool["name"].as_str().unwrap_or_default().to_owned(),
                description: tool["description"].as_str().unwrap_or_default().to_owned(),
                schema: tool["schema"].clone(),
                level: tool["level"].as_str().unwrap_or_default().to_owned(),
            })
            .collect();
        Ok(connection)
    }

    #[cfg(not(unix))]
    pub async fn open(_path: &Path, _token: &str) -> Result<Self, ClientError> {
        Err(ClientError::Unsupported)
    }

    #[cfg(unix)]
    async fn request(&mut self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.next_id += 1;
        let mut line = json!({"id": self.next_id, "method": method, "params": params}).to_string();
        line.push('\n');
        self.writer
            .write_all(line.as_bytes())
            .await
            .map_err(|_| ClientError::Closed)?;
        let answer = self
            .lines
            .next_line()
            .await
            .ok()
            .flatten()
            .ok_or(ClientError::Closed)?;
        let answer: Value = serde_json::from_str(&answer).map_err(|_| ClientError::Closed)?;
        if let Some(error) = answer.get("error") {
            return Err(Failure::new(
                error["code"].as_str().unwrap_or("internal"),
                error["message"].as_str().unwrap_or_default(),
            )
            .into());
        }
        Ok(answer["result"].clone())
    }

    #[cfg(not(unix))]
    async fn request(&mut self, _method: &str, _params: Value) -> Result<Value, ClientError> {
        Err(ClientError::Unsupported)
    }

    /// Usa una herramienta.
    pub async fn call(&mut self, name: &str, args: Value) -> Result<Reply, ClientError> {
        let result = self
            .request("call", json!({"name": name, "args": args}))
            .await?;
        Reply::from_json(&result).ok_or(ClientError::Closed)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use cuelebre_core::Store;
    use cuelebre_core::permit::{ClientKind, Level, Scope};

    fn socket(name: &str) -> PathBuf {
        // Corto: la ruta de un socket tiene un tope de unos cien caracteres.
        std::env::temp_dir().join(format!("cue-{}-{name}.sock", std::process::id()))
    }

    async fn host(name: &str) -> (PathBuf, Arc<local::StoreBackend>, String, String) {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert_account("a", "ana@cuelebre.test", "Ana")
            .unwrap();
        let (_, reader) = store
            .create_client("Lector", ClientKind::Agent, Level::Read, &Scope::default())
            .unwrap();
        let (_, sender) = store
            .create_client("Cartero", ClientKind::Agent, Level::Send, &Scope::default())
            .unwrap();
        let backend = Arc::new(local::StoreBackend::new(store, Box::new(|_| {})));
        let path = socket(name);
        let serving = backend.clone();
        let at = path.clone();
        tokio::spawn(async move { serve(&at, serving).await });
        for _ in 0..100 {
            if path.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        (path, backend, reader, sender)
    }

    #[tokio::test]
    async fn a_client_with_a_token_uses_the_tools_its_level_allows() {
        let (path, _backend, reader, sender) = host("a").await;
        let mut connection = Connection::open(&path, &reader).await.unwrap();
        assert_eq!(
            (connection.client.as_str(), connection.level.as_str()),
            ("Lector", "read")
        );
        assert!(connection.tools.iter().any(|tool| tool.name == "search"));
        assert!(
            !connection
                .tools
                .iter()
                .any(|tool| tool.name == "create_draft")
        );
        let Reply::Done(accounts) = connection.call("list_accounts", json!({})).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(accounts[0]["email"], "ana@cuelebre.test");
        // Lo que su nivel no alcanza se rechaza aquí igual que en cualquier otra vía.
        let refused = connection
            .call("create_draft", json!({"account": "a", "text": "x"}))
            .await;
        assert!(matches!(refused, Err(ClientError::Refused(failure)) if failure.code == "denied"));
        // La conexión sigue sirviendo después de un rechazo.
        assert!(connection.call("list_accounts", json!({})).await.is_ok());

        let mut other = Connection::open(&path, &sender).await.unwrap();
        assert_eq!(other.tools.len(), agent::catalogue().len());
        let Reply::Done(draft) = other
            .call(
                "create_draft",
                json!({"account": "a", "text": "Hola", "to": ["bea@cuelebre.test"]}),
            )
            .await
            .unwrap()
        else {
            panic!()
        };
        let pending = other
            .call("send_draft", json!({"draft": draft["draft"]}))
            .await
            .unwrap();
        assert!(
            matches!(pending, Reply::Pending { ref summary, .. } if summary.contains("bea@cuelebre.test"))
        );
        std::fs::remove_file(&path).unwrap();
    }

    #[tokio::test]
    async fn no_token_no_service_and_revoking_cuts_open_connections() {
        let (path, backend, reader, _) = host("b").await;
        let refused = Connection::open(&path, "cue_inventado").await;
        assert!(
            matches!(refused, Err(ClientError::Refused(failure)) if failure.code == "unauthorized")
        );

        // Sin presentarse no se atiende ninguna llamada.
        let mut raw = tokio::net::UnixStream::connect(&path).await.unwrap();
        raw.write_all(b"{\"id\":1,\"method\":\"call\",\"params\":{\"name\":\"list_accounts\"}}\n")
            .await
            .unwrap();
        let mut answer = String::new();
        BufReader::new(&mut raw)
            .read_line(&mut answer)
            .await
            .unwrap();
        assert!(answer.contains("unauthorized"), "{answer}");

        let mut connection = Connection::open(&path, &reader).await.unwrap();
        connection.call("list_accounts", json!({})).await.unwrap();
        backend
            .with_store(|store| {
                let id = store.client_by_token(&reader).unwrap().unwrap().id.unwrap();
                store.revoke_client(id).unwrap();
            })
            .unwrap();
        let after = connection.call("list_accounts", json!({})).await;
        assert!(
            matches!(after, Err(ClientError::Refused(failure)) if failure.code == "unauthorized")
        );

        // Un segundo anfitrión no le quita el socket al primero.
        let second = serve(&path, backend.clone()).await;
        assert!(matches!(second, Err(ServeError::Taken(_))));
        assert!(matches!(
            Connection::open(&socket("nadie"), &reader).await,
            Err(ClientError::NoHost(_))
        ));
        std::fs::remove_file(&path).unwrap();
    }
}
