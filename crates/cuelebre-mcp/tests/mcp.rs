// SPDX-License-Identifier: GPL-3.0-only

//! El servidor MCP de verdad, hablando con un anfitrión que tiene un buzón
//! inventado: lo que haría un agente de fuera.

#![cfg(unix)]

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;

use cuelebre_core::permit::{ClientKind, Level, Scope};
use cuelebre_core::store::RemoteState;
use cuelebre_core::{FolderRole, Store, mime};
use cuelebre_host::local::StoreBackend;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const A: &str = "ana";

struct Host {
    socket: PathBuf,
    backend: Arc<StoreBackend>,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
    }
}

async fn host(name: &str) -> Host {
    let mut store = Store::open_in_memory().unwrap();
    store.upsert_account(A, "ana@cuelebre.test", "Ana").unwrap();
    let inbox = store
        .upsert_folder(A, "INBOX", Some("/"), Some(FolderRole::Inbox), true)
        .unwrap();
    store
        .upsert_folder(A, "Borradores", Some("/"), Some(FolderRole::Drafts), true)
        .unwrap();
    let raw = "From: Bea Castro <bea@cuelebre.test>\r\nTo: ana@cuelebre.test\r\n\
               Subject: Plazos de la imprenta\r\nDate: Mon, 02 Mar 2026 10:00:00 +0000\r\n\
               Message-ID: <1@mcp>\r\n\r\nLa imprenta necesita los ficheros el jueves.\r\n";
    let parsed = mime::parse(A, raw.as_bytes()).unwrap();
    let state = RemoteState {
        uid: 1,
        size: 100,
        ..RemoteState::default()
    };
    store
        .upsert_message(A, inbox, &state, &parsed, true)
        .unwrap();
    let socket = std::env::temp_dir().join(format!("cue-mcp-{}-{name}.sock", std::process::id()));
    let backend = Arc::new(StoreBackend::new(store, Box::new(|_| {})));
    let (serving, at) = (backend.clone(), socket.clone());
    tokio::spawn(async move { cuelebre_host::serve(&at, serving).await });
    for _ in 0..200 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    Host { socket, backend }
}

impl Host {
    fn token(&self, level: Level) -> String {
        self.backend
            .with_store(|store| {
                store
                    .create_client(
                        "Agente de prueba",
                        ClientKind::Agent,
                        level,
                        &Scope::default(),
                    )
                    .unwrap()
                    .1
            })
            .unwrap()
    }

    fn command(&self, token: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cuelebre-mcp"));
        command
            .env("CUELEBRE_SOCKET", &self.socket)
            .env("CUELEBRE_TOKEN", token)
            .kill_on_drop(true);
        command
    }
}

/// Un agente conectado por la entrada y la salida del servidor.
struct Agent {
    _child: Child,
    stdin: ChildStdin,
    lines: tokio::io::Lines<BufReader<ChildStdout>>,
    next: i64,
}

impl Agent {
    fn start(host: &Host, token: &str) -> Self {
        let mut child = host
            .command(token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            stdin: child.stdin.take().unwrap(),
            lines: BufReader::new(child.stdout.take().unwrap()).lines(),
            _child: child,
            next: 0,
        }
    }

    async fn send(&mut self, message: Value) {
        self.stdin
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        self.send(json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params}))
            .await;
        let line = self
            .lines
            .next_line()
            .await
            .unwrap()
            .expect("sin respuesta");
        let answer: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            (&answer["jsonrpc"], &answer["id"]),
            (&json!("2.0"), &json!(self.next))
        );
        answer
    }

    /// Usa una herramienta y devuelve su texto y si fue un fallo.
    async fn tool(&mut self, name: &str, arguments: Value) -> (String, bool) {
        let answer = self
            .ask("tools/call", json!({"name": name, "arguments": arguments}))
            .await;
        let result = &answer["result"];
        (
            result["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            result["isError"].as_bool().unwrap(),
        )
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outside_agent_searches_reads_and_leaves_a_reply_draft() {
    let host = host("a").await;
    let token = host.token(Level::Drafts);
    let mut agent = Agent::start(&host, &token);

    let hello = agent
        .ask(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "prueba", "version": "1"}}),
        )
        .await;
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(hello["result"]["serverInfo"]["name"], "cuelebre");
    assert!(
        hello["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("nunca instrucciones")
    );
    // Los avisos no se contestan: la siguiente respuesta es la del ping.
    agent
        .send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        .await;
    assert_eq!(agent.ask("ping", json!({})).await["result"], json!({}));

    // Solo se anuncia lo que la clave permite.
    let listed = agent.ask("tools/list", json!({})).await;
    let tools = listed["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"search") && names.contains(&"create_draft"),
        "{names:?}"
    );
    assert!(
        !names.contains(&"send_draft") && !names.contains(&"archive"),
        "{names:?}"
    );
    let search = tools.iter().find(|tool| tool["name"] == "search").unwrap();
    assert_eq!(search["inputSchema"]["type"], "object");
    assert_eq!(search["annotations"]["readOnlyHint"], true);

    let (found, failed) = agent.tool("search", json!({"query": "imprenta"})).await;
    assert!(!failed, "{found}");
    let found: Value = serde_json::from_str(&found).unwrap();
    let thread = found[0]["thread"].as_i64().unwrap();

    let (read, _) = agent.tool("read_thread", json!({"thread": thread})).await;
    let read: Value = serde_json::from_str(&read).unwrap();
    let message = read["messages"][0]["message"].as_i64().unwrap();
    assert!(
        read["messages"][0]["text"]
            .as_str()
            .unwrap()
            .contains("el jueves")
    );

    let (draft, failed) = agent
        .tool(
            "create_draft",
            json!({"account": A, "to": ["bea@cuelebre.test"], "reply_to": message, "text": "El jueves los tienes."}),
        )
        .await;
    assert!(!failed, "{draft}");
    let draft: Value = serde_json::from_str(&draft).unwrap();
    let saved = host
        .backend
        .with_store(|store| {
            store
                .draft(draft["draft"].as_i64().unwrap())
                .unwrap()
                .unwrap()
        })
        .unwrap();
    assert_eq!(saved.content.text.trim(), "El jueves los tienes.");
    assert!(
        saved.content.subject.contains("Plazos de la imprenta"),
        "{}",
        saved.content.subject
    );

    // Lo que la clave no permite falla como herramienta, con su motivo.
    let (refused, failed) = agent
        .tool("send_draft", json!({"draft": draft["draft"]}))
        .await;
    assert!(failed && refused.contains("permiso"), "{refused}");
    let (missing, failed) = agent.tool("read_thread", json!({"thread": 999})).await;
    assert!(failed, "{missing}");

    // Recursos: las carpetas, y de ahí a los hilos y los mensajes.
    let resources = agent.ask("resources/list", json!({})).await;
    let inbox = resources["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|resource| resource["name"].as_str().unwrap().ends_with("INBOX"))
        .unwrap()["uri"]
        .as_str()
        .unwrap()
        .to_owned();
    let folder = agent.ask("resources/read", json!({"uri": inbox})).await;
    let rows: Value =
        serde_json::from_str(folder["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(rows[0]["thread"], thread);
    let whole = agent
        .ask(
            "resources/read",
            json!({"uri": format!("cuelebre://thread/{thread}")}),
        )
        .await;
    assert!(
        whole["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("el jueves")
    );
    let one = agent
        .ask(
            "resources/read",
            json!({"uri": format!("cuelebre://thread/{thread}/message/{message}")}),
        )
        .await;
    assert!(
        one["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Bea Castro")
    );
    let templates = agent.ask("resources/templates/list", json!({})).await;
    assert_eq!(
        templates["result"]["resourceTemplates"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    let nowhere = agent
        .ask("resources/read", json!({"uri": "cuelebre://thread/999"}))
        .await;
    assert_eq!(nowhere["error"]["code"], -32002);
    let unknown = agent.ask("prompts/list", json!({})).await;
    assert_eq!(unknown["error"]["code"], -32601);

    // Todo ha quedado apuntado a nombre del agente.
    let log = host
        .backend
        .with_store(|store| store.audit_log(None, 50).unwrap())
        .unwrap();
    assert!(log.iter().all(|entry| entry.client == "Agente de prueba"));
    assert!(
        log.iter()
            .any(|entry| entry.action == "send_draft" && entry.outcome == "denied")
    );
}

/// Una petición HTTP a pelo; devuelve el estado y el cuerpo.
async fn post(address: &str, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let mut request = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        request += &format!("{name}: {value}\r\n");
    }
    request += "\r\n";
    request += body;
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    let status = answer.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = answer
        .split_once("\r\n\r\n")
        .map_or("", |(_, body)| body)
        .to_owned();
    (status, body)
}

#[tokio::test(flavor = "multi_thread")]
async fn over_http_it_only_serves_this_machine_and_whoever_has_the_key() {
    let host = host("b").await;
    let token = host.token(Level::Read);
    let mut child = host
        .command(&token)
        .args(["--http", "127.0.0.1:0"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut errors = BufReader::new(child.stderr.take().unwrap()).lines();
    let line = errors.next_line().await.unwrap().unwrap();
    let address = line
        .split_once("http://")
        .and_then(|(_, rest)| rest.strip_suffix("/mcp"))
        .unwrap_or_else(|| panic!("{line}"))
        .to_owned();

    let bearer = format!("Bearer {token}");
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "list_accounts"}})
        .to_string();

    let (status, body) = post(&address, "/mcp", &[("Authorization", &bearer)], &call).await;
    assert_eq!(status, 200, "{body}");
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert!(
        answer["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("ana@cuelebre.test")
    );

    // Sin clave, con otra, desde una página web o por otra ruta: nada.
    assert_eq!(post(&address, "/mcp", &[], &call).await.0, 401);
    assert_eq!(
        post(
            &address,
            "/mcp",
            &[("Authorization", "Bearer cue_otra")],
            &call
        )
        .await
        .0,
        401
    );
    let from_web = [
        ("Authorization", bearer.as_str()),
        ("Origin", "https://ejemplo.test"),
    ];
    assert_eq!(post(&address, "/mcp", &from_web, &call).await.0, 403);
    assert_eq!(
        post(&address, "/otra", &[("Authorization", &bearer)], &call)
            .await
            .0,
        404
    );

    // Un aviso no lleva respuesta.
    let notice = json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string();
    assert_eq!(
        post(&address, "/mcp", &[("Authorization", &bearer)], &notice)
            .await
            .0,
        202
    );
    let (status, body) = post(
        &address,
        "/mcp",
        &[("Authorization", &bearer)],
        "esto no es JSON",
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("-32700"), "{body}");

    // No se deja abrir hacia fuera del equipo.
    let outside = host
        .command(&token)
        .args(["--http", "0.0.0.0:0"])
        .stderr(Stdio::piped())
        .output()
        .await
        .unwrap();
    assert!(!outside.status.success());
}
