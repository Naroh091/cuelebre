// SPDX-License-Identifier: GPL-3.0-only

//! Las órdenes que hablan con Cuelebre por su socket: leer, buscar, dejar
//! borradores y ordenar el correo, con los permisos de la clave que se use.
//!
//! Cada orden es una herramienta de `cuelebre_core::agent`, la misma que usa
//! el servidor MCP. Con `--json` la salida es estable y está descrita en
//! `docs/cli.md`.

use std::io::Read;
use std::path::PathBuf;

use cuelebre_host::{ClientError, Connection, Reply, SOCKET_ENV, TOKEN_ENV};
use serde_json::{Map, Value, json};

/// Cómo termina una orden.
#[derive(Debug, PartialEq)]
pub enum Failed {
    /// Mal escrita: se enseña la ayuda.
    Usage(String),
    /// Bien escrita, pero no se ha podido hacer.
    Refused { code: String, message: String },
}

impl Failed {
    fn usage(message: impl Into<String>) -> Self {
        Self::Usage(message.into())
    }
}

/// Una orden ya interpretada: qué herramienta y con qué.
#[derive(Debug, PartialEq)]
pub struct Order {
    pub tool: String,
    pub args: Value,
    /// Cómo enseñar el resultado a una persona.
    pub show: Show,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Show {
    Accounts,
    Folders,
    Threads,
    Thread,
    Text,
    Tools,
    Raw,
}

/// Las opciones de una orden, separadas de lo demás.
struct Words {
    plain: Vec<String>,
    options: Vec<(String, String)>,
    switches: Vec<String>,
}

/// Opciones que no llevan valor.
const SWITCHES: &[&str] = &["full", "json"];

impl Words {
    fn parse(args: &[String]) -> Result<Self, Failed> {
        let mut words = Self {
            plain: Vec::new(),
            options: Vec::new(),
            switches: Vec::new(),
        };
        let mut rest = args.iter();
        while let Some(word) = rest.next() {
            match word.strip_prefix("--") {
                Some(name) if SWITCHES.contains(&name) => words.switches.push(name.to_owned()),
                Some(name) if !name.is_empty() => {
                    let value = rest
                        .next()
                        .ok_or_else(|| Failed::usage(format!("a --{name} le falta su valor")))?;
                    words.options.push((name.to_owned(), value.clone()));
                }
                _ => words.plain.push(word.clone()),
            }
        }
        Ok(words)
    }

    fn has(&self, switch: &str) -> bool {
        self.switches.iter().any(|name| name == switch)
    }

    fn all(&self, name: &str) -> Vec<&str> {
        self.options
            .iter()
            .filter(|(option, _)| option == name)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    fn one(&self, name: &str) -> Option<&str> {
        self.all(name).pop()
    }

    fn number(&self, name: &str) -> Result<Option<i64>, Failed> {
        self.one(name).map(|value| number(name, value)).transpose()
    }

    /// Comprueba que no sobra ninguna opción.
    fn only(&self, known: &[&str]) -> Result<(), Failed> {
        match self
            .options
            .iter()
            .find(|(name, _)| !known.contains(&name.as_str()))
        {
            Some((name, _)) => Err(Failed::usage(format!("opción desconocida: --{name}"))),
            None => Ok(()),
        }
    }
}

fn number(what: &str, value: &str) -> Result<i64, Failed> {
    value
        .parse()
        .map_err(|_| Failed::usage(format!("{what}: «{value}» no es un número")))
}

/// Mete en `args` lo que se haya indicado.
fn put(args: &mut Map<String, Value>, name: &str, value: Option<impl Into<Value>>) {
    if let Some(value) = value {
        args.insert(name.to_owned(), value.into());
    }
}

/// Interpreta una orden. `stdin` se lee solo si hace falta el texto de un
/// borrador y no viene en `--text`.
pub fn order(
    command: &str,
    args: &[String],
    stdin: impl FnOnce() -> String,
) -> Result<Order, Failed> {
    let words = Words::parse(args)?;
    let plain: Vec<&str> = words.plain.iter().map(String::as_str).collect();
    let mut out = Map::new();
    let (tool, show) = match (command, plain.as_slice()) {
        ("accounts", []) => {
            words.only(&[])?;
            ("list_accounts", Show::Accounts)
        }
        ("folders", [account]) => {
            words.only(&[])?;
            put(&mut out, "account", Some(*account));
            ("list_folders", Show::Folders)
        }
        ("threads", [account]) => {
            words.only(&["folder", "limit", "offset"])?;
            put(&mut out, "account", Some(*account));
            for name in ["folder", "limit", "offset"] {
                put(&mut out, name, words.number(name)?);
            }
            ("list_threads", Show::Threads)
        }
        ("search", query) if !query.is_empty() => {
            words.only(&["account", "limit"])?;
            put(&mut out, "query", Some(query.join(" ")));
            put(&mut out, "account", words.one("account"));
            put(&mut out, "limit", words.number("limit")?);
            ("search", Show::Threads)
        }
        ("read", [thread]) => {
            words.only(&[])?;
            put(&mut out, "thread", Some(number("hilo", thread)?));
            if words.has("full") {
                put(&mut out, "full", Some(true));
            }
            ("read_thread", Show::Thread)
        }
        ("attachment", [message, index]) => {
            words.only(&[])?;
            put(&mut out, "message", Some(number("mensaje", message)?));
            put(&mut out, "index", Some(number("posición", index)?));
            ("read_attachment", Show::Text)
        }
        ("draft", [account]) => {
            words.only(&["to", "cc", "subject", "reply-to", "text"])?;
            put(&mut out, "account", Some(*account));
            for name in ["to", "cc"] {
                let list = words.all(name);
                if !list.is_empty() {
                    put(&mut out, name, Some(json!(list)));
                }
            }
            put(&mut out, "subject", words.one("subject"));
            put(&mut out, "reply_to", words.number("reply-to")?);
            let text = match words.one("text") {
                Some(text) => text.to_owned(),
                None => stdin(),
            };
            if text.trim().is_empty() {
                return Err(Failed::usage(
                    "el borrador no tiene texto: pásalo con --text o por la entrada",
                ));
            }
            put(&mut out, "text", Some(text));
            ("create_draft", Show::Raw)
        }
        ("send", [draft]) => {
            words.only(&[])?;
            put(&mut out, "draft", Some(number("borrador", draft)?));
            ("send_draft", Show::Raw)
        }
        ("archive" | "trash", [thread]) => {
            words.only(&[])?;
            put(&mut out, "thread", Some(number("hilo", thread)?));
            (command, Show::Raw)
        }
        ("move", [thread, folder]) => {
            words.only(&[])?;
            put(&mut out, "thread", Some(number("hilo", thread)?));
            put(&mut out, "folder", Some(number("carpeta", folder)?));
            ("move", Show::Raw)
        }
        ("mark", [thread, marks @ ..]) if !marks.is_empty() => {
            words.only(&[])?;
            put(&mut out, "thread", Some(number("hilo", thread)?));
            for mark in marks {
                let (name, value) = match *mark {
                    "read" => ("read", true),
                    "unread" => ("read", false),
                    "flagged" => ("flagged", true),
                    "unflagged" => ("flagged", false),
                    other => {
                        return Err(Failed::usage(format!(
                            "«{other}» no es una marca: read, unread, flagged o unflagged"
                        )));
                    }
                };
                put(&mut out, name, Some(value));
            }
            ("mark", Show::Raw)
        }
        ("tools", []) => {
            words.only(&[])?;
            ("", Show::Tools)
        }
        ("call", [tool]) => {
            words.only(&[])?;
            return Ok(Order {
                tool: (*tool).to_owned(),
                args: json!({}),
                show: Show::Raw,
            });
        }
        ("call", [tool, input]) => {
            words.only(&[])?;
            let args: Value = serde_json::from_str(input)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| Failed::usage("los argumentos de `call` van en un objeto JSON"))?;
            return Ok(Order {
                tool: (*tool).to_owned(),
                args,
                show: Show::Raw,
            });
        }
        _ => {
            return Err(Failed::usage(format!(
                "no se entiende `cuelebre {command}`"
            )));
        }
    };
    Ok(Order {
        tool: tool.to_owned(),
        args: Value::Object(out),
        show,
    })
}

/// Las órdenes que van por el socket.
pub const COMMANDS: &[&str] = &[
    "accounts",
    "folders",
    "threads",
    "search",
    "read",
    "attachment",
    "draft",
    "send",
    "archive",
    "move",
    "mark",
    "trash",
    "tools",
    "call",
];

fn list(value: &Value) -> String {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn word(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// El resultado, para leerlo una persona.
pub fn human(show: Show, value: &Value) -> String {
    let rows = value.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut out = String::new();
    match show {
        Show::Accounts => {
            for row in rows {
                out += &format!("{}  {}\n", word(&row["account"]), word(&row["email"]));
            }
        }
        Show::Folders => {
            for row in rows {
                let role = word(&row["role"]);
                out += &format!(
                    "{:>5}  {}{}  {} mensajes, {} sin leer\n",
                    word(&row["folder"]),
                    word(&row["path"]),
                    if role.is_empty() {
                        String::new()
                    } else {
                        format!(" ({role})")
                    },
                    word(&row["total"]),
                    word(&row["unread"]),
                );
            }
        }
        Show::Threads => {
            for row in rows {
                let unread = row["unread"].as_i64().unwrap_or(0);
                let about = match row["excerpt"].as_str() {
                    Some(excerpt) => excerpt.to_owned(),
                    None => word(&row["snippet"]),
                };
                out += &format!(
                    "{:>6} {} {}  {}\n         {} · {}\n",
                    word(&row["thread"]),
                    if unread > 0 { "●" } else { " " },
                    word(&row["subject"]),
                    word(&row["date"]),
                    list(&row["from"]),
                    about.chars().take(100).collect::<String>(),
                );
            }
            if rows.is_empty() {
                out += "Nada.\n";
            }
        }
        Show::Thread => {
            out += &format!("{}\n", word(&value["subject"]));
            for message in value["messages"].as_array().into_iter().flatten() {
                out += &format!(
                    "\n— {} · {} (mensaje {})\n  Para: {}\n\n{}\n",
                    list(&message["from"]),
                    word(&message["date"]),
                    word(&message["message"]),
                    list(&message["to"]),
                    word(&message["text"]),
                );
                if message["cut"].as_bool().unwrap_or(false) {
                    out += "  […] Recortado; con --full sale entero.\n";
                }
                for attachment in message["attachments"].as_array().into_iter().flatten() {
                    out += &format!(
                        "  Adjunto {}: {} ({}, {} bytes)\n",
                        word(&attachment["index"]),
                        word(&attachment["name"]),
                        word(&attachment["type"]),
                        word(&attachment["size"]),
                    );
                }
            }
        }
        Show::Text => out += &format!("{}\n", word(value)),
        Show::Tools => {
            for row in rows {
                out += &format!(
                    "{}\n    {}\n",
                    word(&row["name"]),
                    word(&row["description"])
                );
            }
        }
        Show::Raw => match value["note"].as_str() {
            Some(note) => {
                out += note;
                if let Some(draft) = value["draft"].as_i64() {
                    out += &format!(" Borrador {draft}.");
                }
                out.push('\n');
            }
            None => {
                out += &serde_json::to_string_pretty(value).unwrap_or_default();
                out.push('\n');
            }
        },
    }
    out
}

fn refused(error: ClientError) -> Failed {
    let (code, message) = match &error {
        ClientError::Refused(failure) => (failure.code.clone(), failure.message.clone()),
        ClientError::NoHost(_) => ("no_host".to_owned(), error.to_string()),
        ClientError::Closed => ("closed".to_owned(), error.to_string()),
        ClientError::Unsupported => ("unavailable".to_owned(), error.to_string()),
    };
    Failed::Refused { code, message }
}

/// Lo que sale por pantalla y con qué código termina el programa.
pub struct Output {
    pub text: String,
    pub code: u8,
}

/// Dónde está el socket y con qué clave se entra.
fn access() -> Result<(PathBuf, String), Failed> {
    let token = std::env::var(TOKEN_ENV)
        .ok()
        .filter(|token| !token.is_empty());
    let token = token.ok_or_else(|| Failed::Refused {
        code: "unauthorized".into(),
        message: format!(
            "falta la clave: créala en Preferencias › Agentes y ponla en la variable {TOKEN_ENV}"
        ),
    })?;
    let socket = cuelebre_host::socket_path().ok_or_else(|| Failed::Refused {
        code: "no_host".into(),
        message: format!("no se sabe dónde está el socket: indícalo en {SOCKET_ENV}"),
    })?;
    Ok((socket, token))
}

async fn perform(order: &Order) -> Result<Reply, Failed> {
    let (socket, token) = access()?;
    let mut connection = Connection::open(&socket, &token).await.map_err(refused)?;
    if order.show == Show::Tools {
        let tools: Vec<Value> = connection
            .tools
            .iter()
            .map(|tool| json!({"name": tool.name, "description": tool.description, "schema": tool.schema}))
            .collect();
        return Ok(Reply::Done(json!(tools)));
    }
    connection
        .call(&order.tool, order.args.clone())
        .await
        .map_err(refused)
}

/// Ejecuta una orden y prepara su salida.
pub async fn run(command: &str, args: &[String]) -> Output {
    let json = args.iter().any(|arg| arg == "--json");
    let result = match order(command, args, || {
        let mut text = String::new();
        let _ = std::io::stdin().read_to_string(&mut text);
        text
    }) {
        Ok(order) => perform(&order).await.map(|reply| (order.show, reply)),
        Err(failed) => Err(failed),
    };
    match result {
        Ok((show, reply)) => Output {
            text: if json {
                format!("{}\n", envelope(&Ok(reply)))
            } else {
                match &reply {
                    Reply::Done(value) => human(show, value),
                    Reply::Pending { summary, .. } => {
                        format!("Pendiente de que lo confirmes en Cuelebre: {summary}\n")
                    }
                }
            },
            code: 0,
        },
        Err(failed) => {
            let code = if matches!(failed, Failed::Usage(_)) {
                2
            } else {
                1
            };
            let text = if json {
                format!("{}\n", envelope(&Err(failed)))
            } else {
                match failed {
                    Failed::Usage(message) | Failed::Refused { message, .. } => {
                        format!("error: {message}\n")
                    }
                }
            };
            Output { text, code }
        }
    }
}

/// La forma de la salida con `--json`. Es un contrato: lo que hay aquí no
/// cambia de nombre ni de sitio.
pub fn envelope(result: &Result<Reply, Failed>) -> Value {
    match result {
        Ok(Reply::Done(value)) => json!({"ok": true, "result": value}),
        Ok(Reply::Pending { approval, summary }) => {
            json!({"ok": true, "pending": {"approval": approval, "summary": summary}})
        }
        Err(Failed::Usage(message)) => {
            json!({"ok": false, "error": {"code": "usage", "message": message}})
        }
        Err(Failed::Refused { code, message }) => {
            json!({"ok": false, "error": {"code": code, "message": message}})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Order, Failed> {
        let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        order(&words[0], &words[1..], || "Texto de la entrada".to_owned())
    }

    #[test]
    fn orders_become_tool_calls() {
        let cases = [
            ("accounts", "list_accounts", json!({})),
            ("folders ana", "list_folders", json!({"account": "ana"})),
            (
                "threads ana --folder 3 --limit 5 --json",
                "list_threads",
                json!({"account": "ana", "folder": 3, "limit": 5}),
            ),
            (
                "search plazos de:bea --account ana",
                "search",
                json!({"query": "plazos de:bea", "account": "ana"}),
            ),
            (
                "read 12 --full",
                "read_thread",
                json!({"thread": 12, "full": true}),
            ),
            (
                "attachment 40 1",
                "read_attachment",
                json!({"message": 40, "index": 1}),
            ),
            (
                "draft ana --to bea@cuelebre.test --to c@cuelebre.test --subject Hola --reply-to 40",
                "create_draft",
                json!({
                    "account": "ana", "to": ["bea@cuelebre.test", "c@cuelebre.test"],
                    "subject": "Hola", "reply_to": 40, "text": "Texto de la entrada",
                }),
            ),
            ("send 7", "send_draft", json!({"draft": 7})),
            ("archive 12", "archive", json!({"thread": 12})),
            ("trash 12", "trash", json!({"thread": 12})),
            ("move 12 4", "move", json!({"thread": 12, "folder": 4})),
            (
                "mark 12 read flagged",
                "mark",
                json!({"thread": 12, "read": true, "flagged": true}),
            ),
            (
                "mark 12 unread",
                "mark",
                json!({"thread": 12, "read": false}),
            ),
            ("call list_accounts", "list_accounts", json!({})),
        ];
        for (line, tool, args) in cases {
            let order = parse(line).unwrap_or_else(|failed| panic!("{line}: {failed:?}"));
            assert_eq!((order.tool.as_str(), &order.args), (tool, &args), "{line}");
        }
    }

    #[test]
    fn what_is_badly_written_is_refused_before_asking() {
        for line in [
            "folders",
            "read doce",
            "threads ana --carpeta 3",
            "threads ana --limit",
            "mark 12 leído",
            "mark 12",
            "call search no-es-json",
            "send",
        ] {
            assert!(matches!(parse(line), Err(Failed::Usage(_))), "{line}");
        }
        let empty = order("draft", &["ana".to_owned()], String::new);
        assert!(matches!(empty, Err(Failed::Usage(_))));
    }

    /// La salida con `--json` es un contrato con quien la lee desde un programa.
    #[test]
    fn json_output_keeps_its_shape() {
        assert_eq!(
            envelope(&Ok(Reply::Done(json!([{"thread": 1}])))).to_string(),
            r#"{"ok":true,"result":[{"thread":1}]}"#
        );
        assert_eq!(
            envelope(&Ok(Reply::Pending {
                approval: 4,
                summary: "Enviar a bea".into()
            }))
            .to_string(),
            r#"{"ok":true,"pending":{"approval":4,"summary":"Enviar a bea"}}"#
        );
        assert_eq!(
            envelope(&Err(Failed::Refused {
                code: "denied".into(),
                message: "sin permiso".into()
            }))
            .to_string(),
            r#"{"error":{"code":"denied","message":"sin permiso"},"ok":false}"#
        );
        assert_eq!(
            envelope(&Err(Failed::usage("mal"))).to_string(),
            r#"{"error":{"code":"usage","message":"mal"},"ok":false}"#
        );
    }

    #[test]
    fn people_get_readable_lists() {
        let threads = json!([
            {"thread": 12, "subject": "Plazos", "from": ["Bea <bea@cuelebre.test>"], "date": "2026-03-02 10:00",
             "messages": 2, "unread": 1, "snippet": "Hola", "excerpt": "los plazos de entrega"},
        ]);
        let text = human(Show::Threads, &threads);
        assert!(text.contains("12 ● Plazos"), "{text}");
        assert!(
            text.contains("Bea <bea@cuelebre.test> · los plazos de entrega"),
            "{text}"
        );
        assert_eq!(human(Show::Threads, &json!([])), "Nada.\n");
        let draft = human(
            Show::Raw,
            &json!({"draft": 7, "note": "Guardado en borradores. No se ha enviado."}),
        );
        assert_eq!(
            draft,
            "Guardado en borradores. No se ha enviado. Borrador 7.\n"
        );
    }
}
