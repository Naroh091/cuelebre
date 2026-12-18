// SPDX-License-Identifier: GPL-3.0-only

//! La línea de órdenes de principio a fin: el programa de verdad, hablando
//! por un socket con un anfitrión que tiene un buzón inventado.

#![cfg(unix)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use cuelebre_core::permit::{ClientKind, Level, Scope};
use cuelebre_core::store::RemoteState;
use cuelebre_core::{FolderRole, Store, mime};
use cuelebre_host::local::StoreBackend;
use serde_json::{Value, json};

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

/// Un anfitrión con una cuenta, dos carpetas y una conversación.
async fn host(name: &str) -> Host {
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
    let raw = "From: Bea Castro <bea@cuelebre.test>\r\nTo: ana@cuelebre.test\r\n\
               Subject: Plazos de la imprenta\r\nDate: Mon, 02 Mar 2026 10:00:00 +0000\r\n\
               Message-ID: <1@cli>\r\n\r\nLa imprenta necesita los ficheros el jueves.\r\n";
    let parsed = mime::parse(A, raw.as_bytes()).unwrap();
    let state = RemoteState {
        uid: 1,
        size: 100,
        ..RemoteState::default()
    };
    store
        .upsert_message(A, inbox, &state, &parsed, true)
        .unwrap();
    let socket = std::env::temp_dir().join(format!("cue-cli-{}-{name}.sock", std::process::id()));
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
                    .create_client("Prueba", ClientKind::Agent, level, &Scope::default())
                    .unwrap()
                    .1
            })
            .unwrap()
    }

    /// Ejecuta `cuelebre` con una clave y devuelve su código, su salida y sus errores.
    async fn run(&self, token: Option<&str>, args: &[&str], input: &str) -> (i32, String, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cuelebre"));
        command
            .args(args)
            .env("CUELEBRE_SOCKET", &self.socket)
            .env_remove("CUELEBRE_TOKEN");
        if let Some(token) = token {
            command.env("CUELEBRE_TOKEN", token);
        }
        let input = input.to_owned();
        tokio::task::spawn_blocking(move || {
            use std::io::Write;
            use std::process::Stdio;
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            (
                output.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&output.stdout).into_owned(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        })
        .await
        .unwrap()
    }

    /// Como `run`, con `--json`: el código y lo que ha salido, ya interpretado.
    async fn json(&self, token: &str, args: &[&str], input: &str) -> (i32, Value) {
        let mut all = args.to_vec();
        all.push("--json");
        let (code, out, err) = self.run(Some(token), &all, input).await;
        let value = serde_json::from_str(&out)
            .unwrap_or_else(|_| panic!("{args:?} no ha dado JSON: {out:?} {err:?}"));
        (code, value)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mailbox_is_read_and_tidied_from_the_terminal() {
    let host = host("a").await;
    let token = host.token(Level::Send);

    let (code, accounts) = host.json(&token, &["accounts"], "").await;
    assert_eq!(code, 0);
    assert_eq!(
        accounts,
        json!({"ok": true, "result": [{"account": "ana", "email": "ana@cuelebre.test", "name": "Ana"}]})
    );

    let (_, folders) = host.json(&token, &["folders", A], "").await;
    let by_role = |role: &str| {
        folders["result"]
            .as_array()
            .unwrap()
            .iter()
            .find(|folder| folder["role"] == role)
            .unwrap_or_else(|| panic!("falta {role}: {folders}"))
            .clone()
    };
    let inbox = by_role("inbox");
    assert_eq!(
        (
            inbox["path"].as_str(),
            inbox["total"].as_i64(),
            inbox["unread"].as_i64()
        ),
        (Some("INBOX"), Some(1), Some(1))
    );
    let archive = by_role("archive")["folder"].as_i64().unwrap();

    // Buscar da el hilo, con las claves de siempre.
    let (_, found) = host
        .json(&token, &["search", "imprenta", "from:bea"], "")
        .await;
    let row = &found["result"][0];
    let mut keys: Vec<&str> = row
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "account", "date", "excerpt", "from", "messages", "snippet", "subject", "thread",
            "unread"
        ]
    );
    assert_eq!(row["subject"], "Plazos de la imprenta");
    let thread = row["thread"].as_i64().unwrap().to_string();

    let (_, listed) = host.json(&token, &["threads", A, "--limit", "5"], "").await;
    assert_eq!(listed["result"][0]["thread"].to_string(), thread);

    let (_, read) = host.json(&token, &["read", &thread], "").await;
    let message = &read["result"]["messages"][0];
    assert_eq!(message["from"], json!(["Bea Castro <bea@cuelebre.test>"]));
    assert!(message["text"].as_str().unwrap().contains("el jueves"));
    let message_id = message["message"].as_i64().unwrap().to_string();

    // Para una persona, lo mismo en texto.
    let (code, text, _) = host.run(Some(&token), &["read", &thread], "").await;
    assert_eq!(code, 0);
    assert!(text.starts_with("Plazos de la imprenta\n"), "{text}");
    assert!(
        text.contains("La imprenta necesita los ficheros el jueves."),
        "{text}"
    );

    // Responder deja un borrador; el texto llega por la entrada.
    let (code, draft) = host
        .json(
            &token,
            &[
                "draft",
                A,
                "--to",
                "bea@cuelebre.test",
                "--reply-to",
                &message_id,
            ],
            "El jueves los tienes.\n",
        )
        .await;
    assert_eq!(code, 0, "{draft}");
    let draft_id = draft["result"]["draft"].as_i64().unwrap();
    let saved = host
        .backend
        .with_store(|store| store.draft(draft_id).unwrap().unwrap())
        .unwrap();
    assert_eq!(saved.content.text.trim(), "El jueves los tienes.");
    assert_eq!(saved.content.to[0].email, "bea@cuelebre.test");

    // Enviar no envía: queda esperando al usuario.
    let (code, sent) = host
        .json(&token, &["send", &draft_id.to_string()], "")
        .await;
    assert_eq!(code, 0);
    assert_eq!(sent["ok"], true);
    assert!(sent["pending"]["approval"].is_i64(), "{sent}");
    assert!(
        sent["pending"]["summary"]
            .as_str()
            .unwrap()
            .contains("bea@cuelebre.test")
    );
    assert!(sent.get("result").is_none());

    // Marcar, mover y archivar se hacen al momento.
    let (code, marked) = host
        .json(&token, &["mark", &thread, "read", "flagged"], "")
        .await;
    assert_eq!((code, &marked["ok"]), (0, &json!(true)), "{marked}");
    let (_, after) = host.json(&token, &["threads", A], "").await;
    assert_eq!(after["result"][0]["unread"], 0);
    let (code, moved) = host
        .json(&token, &["move", &thread, &archive.to_string()], "")
        .await;
    assert_eq!((code, &moved["ok"]), (0, &json!(true)), "{moved}");

    let log = host
        .backend
        .with_store(|store| store.audit_log(None, 50).unwrap())
        .unwrap();
    for action in [
        "search",
        "read_thread",
        "create_draft",
        "send_draft",
        "mark",
        "move",
    ] {
        assert!(
            log.iter().any(|entry| entry.action == action),
            "falta {action} en el registro"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_key_does_not_allow_fails_with_a_reason() {
    let host = host("b").await;
    let reader = host.token(Level::Read);

    let (code, refused) = host
        .json(
            &reader,
            &["draft", A, "--to", "bea@cuelebre.test", "--text", "Hola"],
            "",
        )
        .await;
    assert_eq!(code, 1);
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["error"]["code"], "denied");
    assert!(refused["error"]["message"].is_string());
    let (code, _) = host.json(&reader, &["archive", "1"], "").await;
    assert_eq!(code, 1);
    let (_, tools) = host.json(&reader, &["tools"], "").await;
    let names: Vec<&str> = tools["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"search") && !names.contains(&"create_draft"),
        "{names:?}"
    );

    let (code, missing) = host.json(&reader, &["read", "999"], "").await;
    assert_eq!(
        (code, missing["error"]["code"].as_str()),
        (1, Some("not_found"))
    );

    let (code, bad) = host.json("cue_inventada", &["accounts"], "").await;
    assert_eq!(
        (code, bad["error"]["code"].as_str()),
        (1, Some("unauthorized"))
    );

    // Sin clave, sin --json: el motivo va por los errores y no sale nada más.
    let (code, out, err) = host.run(None, &["accounts"], "").await;
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.contains("CUELEBRE_TOKEN"), "{err}");

    // Mal escrita: código 2, sin llegar a preguntar.
    let (code, wrong) = host.json(&reader, &["read", "doce"], "").await;
    assert_eq!((code, wrong["error"]["code"].as_str()), (2, Some("usage")));

    // Sin nadie al otro lado se dice qué hacer.
    let mut nobody = Command::new(env!("CARGO_BIN_EXE_cuelebre"));
    let output = nobody
        .args(["accounts", "--json"])
        .env(
            "CUELEBRE_SOCKET",
            std::env::temp_dir().join("cue-cli-nadie.sock"),
        )
        .env("CUELEBRE_TOKEN", &reader)
        .output()
        .unwrap();
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer["error"]["code"], "no_host");
    assert!(
        answer["error"]["message"]
            .as_str()
            .unwrap()
            .contains("cuelebre daemon")
    );
}
