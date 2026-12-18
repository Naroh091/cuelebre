// SPDX-License-Identifier: GPL-3.0-only

//! Las herramientas con las que un cliente usa el correo.
//!
//! Son las mismas para el asistente de la aplicación, la línea de órdenes, el
//! servidor MCP y las Views: una sola lista y una sola puerta ([`call`]), que
//! es donde se comprueban los permisos de [`crate::permit`], se cuenta el
//! ritmo de peticiones y se apunta todo en el registro.
//!
//! Lo que devuelven es JSON compacto, pensado para caber en el contexto de un
//! modelo. Enviar y borrar no se ejecutan aquí: quedan a la espera de que el
//! usuario los confirme en la aplicación ([`Outcome::Pending`]).

use serde_json::{Value, json};

use crate::permit::{Approval, CALLS_PER_MINUTE, CHANGES_PER_MINUTE, Client, Level};
use crate::store::{MessageDetail, MessageSummary, Store, StoreError, ThreadSummary};
use crate::{Address, DraftContent, DraftMode, FolderRole, Mark, TaskKind, clean};

/// Una herramienta, tal como se describe a un modelo.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    /// Esquema JSON de sus argumentos.
    pub schema: Value,
    /// Nivel mínimo para usarla.
    pub level: Level,
}

/// Lo que resulta de usar una herramienta.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Hecho. `touched` son las cuentas con algo nuevo que llevar al servidor.
    Done { value: Value, touched: Vec<String> },
    /// A la espera de que el usuario lo confirme en la aplicación.
    Pending { approval: i64, summary: String },
    /// Permitido, pero el contenido hay que pedirlo al servidor de correo.
    Attachment { message_id: i64, index: u32 },
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("sin permiso: {0}")]
    Denied(String),
    #[error("{0}")]
    Invalid(String),
    #[error("no existe o está fuera de lo que este cliente puede ver: {0}")]
    NotFound(String),
    #[error("demasiadas peticiones seguidas; espera un momento")]
    Busy,
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl ToolError {
    fn outcome(&self) -> &'static str {
        match self {
            Self::Denied(_) | Self::Busy => "denied",
            _ => "error",
        }
    }
}

type ToolResult<T> = Result<T, ToolError>;

/// Lo que hay que hacer cuando el usuario confirma una petición.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approved {
    /// Ya está hecho aquí; falta llevarlo al servidor de estas cuentas.
    Queued(Vec<String>),
    /// Hay que enviar este borrador.
    Send { draft_id: i64 },
}

const MAX_LIMIT: u64 = 50;
/// Caracteres de cada mensaje al leer un hilo, y al pedirlo entero.
const TEXT_CHARS: usize = 4_000;
const FULL_TEXT_CHARS: usize = 30_000;

fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

/// Todas las herramientas.
pub fn catalogue() -> Vec<Tool> {
    let thread = json!({"type": "integer", "description": "Número del hilo, tal como lo dan search y list_threads."});
    vec![
        Tool {
            name: "list_accounts",
            description: "Cuentas de correo a las que tienes acceso, con su dirección.",
            schema: object(json!({}), &[]),
            level: Level::Read,
        },
        Tool {
            name: "list_folders",
            description: "Carpetas de una cuenta, con su papel (inbox, sent, archive…) y cuántos mensajes tienen sin leer.",
            schema: object(
                json!({"account": {"type": "string", "description": "Identificador de la cuenta."}}),
                &["account"],
            ),
            level: Level::Read,
        },
        Tool {
            name: "search",
            description: "Busca conversaciones. Admite palabras, \"frases exactas\", OR, -excluir y filtros: \
                from:, to:, subject:, in:carpeta, is:unread, is:flagged, has:attachment, before:AAAA-MM-DD, \
                after:AAAA-MM-DD. Si hay búsqueda por significado, también encuentra lo que dice lo mismo con \
                otras palabras. Devuelve hilos con un extracto; para leerlos usa read_thread.",
            schema: object(
                json!({
                    "query": {"type": "string"},
                    "account": {"type": "string", "description": "Solo en esta cuenta. Sin él, en todas."},
                    "limit": {"type": "integer", "description": "Cuántos hilos como mucho (15 si no se indica, 50 como máximo)."},
                }),
                &["query"],
            ),
            level: Level::Read,
        },
        Tool {
            name: "list_threads",
            description: "Conversaciones más recientes de una cuenta, o de una de sus carpetas.",
            schema: object(
                json!({
                    "account": {"type": "string"},
                    "folder": {"type": "integer", "description": "Número de carpeta, de list_folders. Sin él, toda la cuenta."},
                    "limit": {"type": "integer"},
                    "offset": {"type": "integer", "description": "Cuántos saltarse, para seguir una lista."},
                }),
                &["account"],
            ),
            level: Level::Read,
        },
        Tool {
            name: "read_thread",
            description: "Lee una conversación: cada mensaje con remitente, fecha, adjuntos y lo que su autor \
                escribió, sin el texto citado ni las firmas. Con full, el texto completo.",
            schema: object(
                json!({"thread": thread, "full": {"type": "boolean"}}),
                &["thread"],
            ),
            level: Level::Read,
        },
        Tool {
            name: "read_attachment",
            description: "Contenido de un adjunto. Solo devuelve texto de los que lo son (texto, CSV, JSON, HTML…); \
                de los demás, su nombre, tipo y tamaño.",
            schema: object(
                json!({
                    "message": {"type": "integer", "description": "Número del mensaje, de read_thread."},
                    "index": {"type": "integer", "description": "Posición del adjunto, de read_thread."},
                }),
                &["message", "index"],
            ),
            level: Level::Read,
        },
        Tool {
            name: "create_draft",
            description: "Deja un borrador en la carpeta de borradores. No envía nada: el usuario lo revisa. \
                Con reply_to queda como respuesta dentro del hilo de ese mensaje.",
            schema: object(
                json!({
                    "account": {"type": "string", "description": "Cuenta desde la que se enviaría."},
                    "to": {"type": "array", "items": {"type": "string"}, "description": "Direcciones de correo."},
                    "cc": {"type": "array", "items": {"type": "string"}},
                    "subject": {"type": "string"},
                    "text": {"type": "string", "description": "Cuerpo del mensaje, en texto sin formato."},
                    "reply_to": {"type": "integer", "description": "Número del mensaje al que responde."},
                }),
                &["account", "text"],
            ),
            level: Level::Drafts,
        },
        Tool {
            name: "send_draft",
            description: "Pide enviar un borrador. No se envía hasta que el usuario lo confirma en Cuelebre.",
            schema: object(
                json!({"draft": {"type": "integer", "description": "Número del borrador, de create_draft."}}),
                &["draft"],
            ),
            level: Level::Send,
        },
        Tool {
            name: "archive",
            description: "Saca una conversación de la bandeja de entrada y la deja en el archivo.",
            schema: object(json!({"thread": thread}), &["thread"]),
            level: Level::Reversible,
        },
        Tool {
            name: "move",
            description: "Mueve una conversación a otra carpeta de la misma cuenta.",
            schema: object(
                json!({"thread": thread, "folder": {"type": "integer", "description": "Carpeta de destino."}}),
                &["thread", "folder"],
            ),
            level: Level::Reversible,
        },
        Tool {
            name: "mark",
            description: "Marca una conversación como leída o no leída, o como destacada o no.",
            schema: object(
                json!({"thread": thread, "read": {"type": "boolean"}, "flagged": {"type": "boolean"}}),
                &["thread"],
            ),
            level: Level::Reversible,
        },
        Tool {
            name: "trash",
            description: "Pide enviar una conversación a la papelera. No se hace hasta que el usuario lo confirma en Cuelebre.",
            schema: object(json!({"thread": thread}), &["thread"]),
            level: Level::Send,
        },
    ]
}

/// Las herramientas que el nivel de un cliente le permite usar.
pub fn available(client: &Client) -> Vec<Tool> {
    catalogue()
        .into_iter()
        .filter(|tool| tool.level <= client.level)
        .collect()
}

fn integer(args: &Value, name: &str) -> ToolResult<i64> {
    args[name]
        .as_i64()
        .ok_or_else(|| ToolError::Invalid(format!("falta `{name}` o no es un número")))
}

fn text<'a>(args: &'a Value, name: &str) -> ToolResult<&'a str> {
    args[name]
        .as_str()
        .ok_or_else(|| ToolError::Invalid(format!("falta `{name}` o no es un texto")))
}

fn limit(args: &Value, default: u64) -> u32 {
    args["limit"]
        .as_u64()
        .unwrap_or(default)
        .clamp(1, MAX_LIMIT) as u32
}

fn people(list: &[Address]) -> Vec<String> {
    list.iter()
        .map(|address| match &address.name {
            Some(name) if !name.is_empty() => format!("{name} <{}>", address.email),
            _ => address.email.clone(),
        })
        .collect()
}

fn when(date: Option<i64>) -> Value {
    date.map_or(Value::Null, |date| json!(clean::date_time(date)))
}

fn account(store: &Store, client: &Client, id: &str) -> ToolResult<crate::Account> {
    store
        .account(id)?
        .filter(|account| client.scope.allows_account(&account.id))
        .ok_or_else(|| ToolError::NotFound(format!("la cuenta {id}")))
}

fn accounts(store: &Store, client: &Client) -> ToolResult<Vec<crate::Account>> {
    Ok(store
        .accounts()?
        .into_iter()
        .filter(|account| client.scope.allows_account(&account.id))
        .collect())
}

/// Copias de los mensajes de un hilo que el cliente puede ver.
fn visible_copies(
    store: &Store,
    client: &Client,
    thread_id: i64,
) -> ToolResult<Vec<MessageSummary>> {
    let allowed = store
        .thread_account(thread_id)?
        .is_some_and(|account| client.scope.allows_account(&account));
    let copies: Vec<MessageSummary> = if allowed {
        store
            .thread_messages(thread_id)?
            .into_iter()
            .filter(|message| {
                client.scope.allows_folder(message.folder_id)
                    && message
                        .from
                        .iter()
                        .all(|sender| client.scope.allows_sender(&sender.email))
            })
            .collect()
    } else {
        Vec::new()
    };
    if copies.is_empty() {
        // Lo mismo si no existe que si no se puede ver: no se da pistas.
        return Err(ToolError::NotFound(format!("el hilo {thread_id}")));
    }
    Ok(copies)
}

/// Mensajes de un hilo que el cliente puede ver, con su contenido.
fn visible_details(
    store: &Store,
    client: &Client,
    thread_id: i64,
) -> ToolResult<Vec<MessageDetail>> {
    let copies = visible_copies(store, client, thread_id)?;
    Ok(store
        .thread_details(thread_id, copies.first().map(|copy| copy.folder_id))?
        .into_iter()
        .filter(|detail| {
            copies
                .iter()
                .any(|copy| copy.stable_id == detail.summary.stable_id)
        })
        .collect())
}

fn thread_row(
    store: &Store,
    account_id: &str,
    thread: &ThreadSummary,
    excerpt: Option<&str>,
) -> ToolResult<Value> {
    let mut row = json!({
        "thread": thread.id,
        "account": account_id,
        "subject": thread.subject,
        "from": people(&store.thread_participants(thread.id)?),
        "date": when(thread.last_date),
        "messages": thread.message_count,
        "unread": thread.unread_count,
        "snippet": thread.snippet,
    });
    if let Some(excerpt) = excerpt {
        row["excerpt"] =
            json!(excerpt.replace([crate::store::MARK_START, crate::store::MARK_END], ""));
    }
    Ok(row)
}

/// Agrupa copias por carpeta, con sus UID.
fn by_folder(copies: &[MessageSummary]) -> Vec<(i64, Vec<u32>)> {
    let mut groups: Vec<(i64, Vec<u32>)> = Vec::new();
    for copy in copies {
        match groups
            .iter_mut()
            .find(|(folder, _)| *folder == copy.folder_id)
        {
            Some((_, uids)) => uids.push(copy.uid),
            None => groups.push((copy.folder_id, vec![copy.uid])),
        }
    }
    groups
}

fn parse_addresses(args: &Value, name: &str) -> ToolResult<Vec<Address>> {
    let Some(list) = args.get(name).filter(|value| !value.is_null()) else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or_else(|| ToolError::Invalid(format!("`{name}` debe ser una lista de direcciones")))?;
    list.iter()
        .map(|entry| {
            let raw = entry.as_str().unwrap_or_default().trim();
            // Se admite «Nombre <dirección>».
            let (name, email) = match raw.rsplit_once('<') {
                Some((name, rest)) => (
                    Some(name.trim().trim_matches('"').to_owned()).filter(|name| !name.is_empty()),
                    rest.trim_end_matches('>').trim(),
                ),
                None => (None, raw),
            };
            let address = Address {
                name,
                email: email.to_owned(),
            };
            if address.looks_valid() {
                Ok(address)
            } else {
                Err(ToolError::Invalid(format!(
                    "«{raw}» no es una dirección de correo"
                )))
            }
        })
        .collect()
}

fn done(value: Value) -> ToolResult<Outcome> {
    Ok(Outcome::Done {
        value,
        touched: Vec::new(),
    })
}

fn run(
    store: &mut Store,
    client: &Client,
    name: &str,
    args: &Value,
) -> ToolResult<(Outcome, String)> {
    match name {
        "list_accounts" => {
            let list: Vec<Value> = accounts(store, client)?
                .into_iter()
                .map(|account| json!({"account": account.id, "email": account.email, "name": account.display_name}))
                .collect();
            Ok((done(json!(list))?, String::new()))
        }
        "list_folders" => {
            let account = account(store, client, text(args, "account")?)?;
            let mut list = Vec::new();
            for folder in store.folders(&account.id)? {
                if !folder.selectable || !client.scope.allows_folder(folder.id) {
                    continue;
                }
                let (total, unread) = store.folder_counts(folder.id)?;
                list.push(json!({
                    "folder": folder.id,
                    "path": folder.path,
                    "role": folder.role.map(FolderRole::as_str),
                    "total": total,
                    "unread": unread,
                }));
            }
            Ok((done(json!(list))?, format!("cuenta {}", account.email)))
        }
        "search" => {
            let query = text(args, "query")?;
            let limit = limit(args, 15);
            let searched = match args["account"].as_str() {
                Some(id) => vec![account(store, client, id)?],
                None => accounts(store, client)?,
            };
            let mut rows = Vec::new();
            for account in &searched {
                for found in store.search_threads(&account.id, query, limit)? {
                    if visible_copies(store, client, found.thread.id).is_ok() {
                        rows.push(thread_row(
                            store,
                            &account.id,
                            &found.thread,
                            found.excerpt.as_deref(),
                        )?);
                    }
                }
            }
            rows.truncate(limit as usize);
            Ok((
                done(json!(rows))?,
                format!("«{}»", clean::truncate(query, 120)),
            ))
        }
        "list_threads" => {
            let account = account(store, client, text(args, "account")?)?;
            let folder = args["folder"].as_i64();
            if let Some(folder) = folder {
                let known = store.folder(folder)?.is_some_and(|found| {
                    found.account_id == account.id && client.scope.allows_folder(folder)
                });
                if !known {
                    return Err(ToolError::NotFound(format!("la carpeta {folder}")));
                }
            }
            let offset = args["offset"].as_u64().unwrap_or(0).min(100_000) as u32;
            let mut rows = Vec::new();
            for thread in store.threads(&account.id, folder, limit(args, 20), offset)? {
                if visible_copies(store, client, thread.id).is_ok() {
                    rows.push(thread_row(store, &account.id, &thread, None)?);
                }
            }
            Ok((done(json!(rows))?, format!("cuenta {}", account.email)))
        }
        "read_thread" => {
            let thread_id = integer(args, "thread")?;
            let full = args["full"].as_bool().unwrap_or(false);
            let details = visible_details(store, client, thread_id)?;
            let subject = details
                .first()
                .map(|detail| detail.summary.subject.clone())
                .unwrap_or_default();
            let messages: Vec<Value> = details
                .into_iter()
                .map(|detail| {
                    let readable = clean::readable(detail.text.as_deref(), detail.html.as_deref());
                    let own = clean::own_words(&readable);
                    let body = if full || own.trim().is_empty() { readable.trim().to_owned() } else { own };
                    let max = if full { FULL_TEXT_CHARS } else { TEXT_CHARS };
                    let cut = body.chars().count() > max;
                    json!({
                        "message": detail.summary.id,
                        "folder": detail.summary.folder_id,
                        "from": people(&detail.summary.from),
                        "to": people(&detail.to),
                        "cc": people(&detail.cc),
                        "date": when(detail.summary.date),
                        "unread": !detail.summary.flags.seen,
                        "flagged": detail.summary.flags.flagged,
                        "text": clean::truncate(&body, max),
                        "cut": cut,
                        "attachments": detail.attachments.iter().filter(|attachment| !attachment.inline).map(|attachment| json!({
                            "index": attachment.part_index,
                            "name": attachment.filename,
                            "type": attachment.content_type,
                            "size": attachment.size,
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect();
            Ok((
                done(json!({"thread": thread_id, "subject": subject, "messages": messages}))?,
                format!("hilo {thread_id}: {}", clean::truncate(&subject, 80)),
            ))
        }
        "read_attachment" => {
            let message_id = integer(args, "message")?;
            let index = integer(args, "index")? as u32;
            let source = store
                .message_source(message_id)?
                .ok_or_else(|| ToolError::NotFound(format!("el mensaje {message_id}")))?;
            // El mensaje tiene que estar en un hilo que el cliente vea.
            let thread_id: Option<i64> = store.message_thread(message_id)?;
            let seen = match thread_id {
                Some(thread_id) => visible_copies(store, client, thread_id)?
                    .iter()
                    .any(|copy| copy.stable_id == source.stable_id),
                None => false,
            };
            if !seen
                || !source
                    .attachments
                    .iter()
                    .any(|attachment| attachment.part_index == index)
            {
                return Err(ToolError::NotFound(format!(
                    "el adjunto {index} del mensaje {message_id}"
                )));
            }
            Ok((
                Outcome::Attachment { message_id, index },
                format!("mensaje {message_id}, adjunto {index}"),
            ))
        }
        "create_draft" => {
            let account = account(store, client, text(args, "account")?)?;
            let body = text(args, "text")?;
            let mut content = DraftContent {
                to: parse_addresses(args, "to")?,
                cc: parse_addresses(args, "cc")?,
                subject: args["subject"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                text: body.to_owned(),
                ..DraftContent::default()
            };
            if let Some(message_id) = args["reply_to"].as_i64() {
                let thread_id = store
                    .message_thread(message_id)?
                    .ok_or_else(|| ToolError::NotFound(format!("el mensaje {message_id}")))?;
                let details = visible_details(store, client, thread_id)?;
                let original = details
                    .iter()
                    .find(|detail| detail.summary.id == message_id)
                    .ok_or_else(|| ToolError::NotFound(format!("el mensaje {message_id}")))?;
                let context = store
                    .reply_context(message_id)?
                    .filter(|context| context.account_id == account.id)
                    .ok_or_else(|| {
                        ToolError::Invalid("ese mensaje es de otra cuenta".to_owned())
                    })?;
                content.mode = DraftMode::Reply;
                content.in_reply_to = context.message_id;
                content.references = context.references;
                if content.to.is_empty() {
                    content.to = if context.reply_to.is_empty() {
                        original.summary.from.clone()
                    } else {
                        context.reply_to
                    };
                }
                if content.subject.is_empty() {
                    content.subject = format!(
                        "Re: {}",
                        crate::store::base_subject(&original.summary.subject)
                    );
                }
            }
            let draft = store.save_draft(None, &account.id, &content)?;
            // Cerrado, para que suba al servidor sin esperar a nadie.
            store.close_draft(draft)?;
            let detail = format!(
                "borrador {draft} para {}: {}",
                people(&content.to).join(", "),
                clean::truncate(&content.subject, 80)
            );
            Ok((
                Outcome::Done {
                    value: json!({"draft": draft, "note": "Guardado en borradores. No se ha enviado."}),
                    touched: vec![account.id],
                },
                detail,
            ))
        }
        "send_draft" => {
            let draft_id = integer(args, "draft")?;
            let draft = store
                .draft(draft_id)?
                .filter(|draft| !draft.closed && client.scope.allows_account(&draft.account_id))
                .ok_or_else(|| ToolError::NotFound(format!("el borrador {draft_id}")))?;
            let recipients: Vec<&Address> =
                [&draft.content.to, &draft.content.cc, &draft.content.bcc]
                    .into_iter()
                    .flatten()
                    .collect();
            if recipients.is_empty() {
                return Err(ToolError::Invalid(
                    "el borrador no tiene destinatarios".to_owned(),
                ));
            }
            if let Some(bad) = recipients.iter().find(|address| !address.looks_valid()) {
                return Err(ToolError::Invalid(format!(
                    "«{}» no es una dirección de correo",
                    bad.email
                )));
            }
            let from = store
                .account(&draft.account_id)?
                .map(|account| account.email)
                .unwrap_or_default();
            let summary = format!(
                "Enviar «{}» a {} desde {from}",
                clean::truncate(&draft.content.subject, 80),
                recipients
                    .iter()
                    .map(|address| address.email.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            let approval = store.request_approval(
                client,
                "send_draft",
                &summary,
                &json!({"draft": draft_id, "account": draft.account_id, "text": clean::truncate(&draft.content.text, 2000)}),
            )?;
            Ok((
                Outcome::Pending {
                    approval,
                    summary: summary.clone(),
                },
                summary,
            ))
        }
        "archive" | "move" | "mark" | "trash" => {
            let thread_id = integer(args, "thread")?;
            let copies = visible_copies(store, client, thread_id)?;
            let account_id = store.thread_account(thread_id)?.unwrap_or_default();
            let folders = store.folders(&account_id)?;
            let role_of = |folder_id: i64| {
                folders
                    .iter()
                    .find(|folder| folder.id == folder_id)
                    .and_then(|folder| folder.role)
            };
            let subject = store
                .thread_details(thread_id, None)?
                .first()
                .map(|detail| detail.summary.subject.clone())
                .unwrap_or_default();
            let detail = format!("hilo {thread_id}: {}", clean::truncate(&subject, 80));
            let mut kinds: Vec<TaskKind> = Vec::new();
            match name {
                "archive" => {
                    let destination = store.archive_folder(&account_id)?.ok_or_else(|| {
                        ToolError::Invalid("la cuenta no tiene carpeta de archivo".to_owned())
                    })?;
                    let inbox: Vec<MessageSummary> = copies
                        .into_iter()
                        .filter(|copy| role_of(copy.folder_id) == Some(FolderRole::Inbox))
                        .collect();
                    for (folder_id, uids) in by_folder(&inbox) {
                        kinds.push(TaskKind::Move {
                            folder_id,
                            uids,
                            destination_id: destination,
                        });
                    }
                }
                "move" => {
                    let destination = integer(args, "folder")?;
                    let target = folders
                        .iter()
                        .find(|folder| {
                            folder.id == destination
                                && folder.selectable
                                && client.scope.allows_folder(folder.id)
                        })
                        .ok_or_else(|| ToolError::NotFound(format!("la carpeta {destination}")))?;
                    if target.role == Some(FolderRole::Trash) {
                        return Err(ToolError::Invalid(
                            "para enviar a la papelera usa trash".to_owned(),
                        ));
                    }
                    let movable: Vec<MessageSummary> = copies
                        .into_iter()
                        .filter(|copy| {
                            copy.folder_id != destination
                                && !matches!(
                                    role_of(copy.folder_id),
                                    Some(
                                        FolderRole::Sent
                                            | FolderRole::Drafts
                                            | FolderRole::Trash
                                            | FolderRole::All
                                    )
                                )
                        })
                        .collect();
                    for (folder_id, uids) in by_folder(&movable) {
                        kinds.push(TaskKind::Move {
                            folder_id,
                            uids,
                            destination_id: destination,
                        });
                    }
                }
                "mark" => {
                    let read = args["read"].as_bool();
                    let flagged = args["flagged"].as_bool();
                    if read.is_none() && flagged.is_none() {
                        return Err(ToolError::Invalid("indica `read` o `flagged`".to_owned()));
                    }
                    for (folder_id, uids) in by_folder(&copies) {
                        for (mark, value) in [(Mark::Seen, read), (Mark::Flagged, flagged)] {
                            if let Some(value) = value {
                                kinds.push(TaskKind::SetMark {
                                    folder_id,
                                    uids: uids.clone(),
                                    mark,
                                    value,
                                });
                            }
                        }
                    }
                }
                _ => {
                    let summary =
                        format!("Enviar a la papelera «{}»", clean::truncate(&subject, 80));
                    let approval = store.request_approval(
                        client,
                        "trash",
                        &summary,
                        &json!({"thread": thread_id, "account": account_id}),
                    )?;
                    return Ok((Outcome::Pending { approval, summary }, detail));
                }
            }
            let changed = kinds.len();
            for kind in &kinds {
                store.enqueue_task(&account_id, kind)?;
            }
            Ok((
                Outcome::Done {
                    value: json!({"thread": thread_id, "done": changed > 0}),
                    touched: if changed > 0 {
                        vec![account_id]
                    } else {
                        Vec::new()
                    },
                },
                detail,
            ))
        }
        _ => Err(ToolError::Invalid(format!(
            "no hay ninguna herramienta llamada {name}"
        ))),
    }
}

/// Usa una herramienta en nombre de un cliente.
///
/// Comprueba el nivel, el alcance y el ritmo de peticiones, y lo apunta todo
/// en el registro, salga bien o mal.
pub fn call(store: &mut Store, client: &Client, name: &str, args: &Value) -> ToolResult<Outcome> {
    let result = (|| {
        let tool = catalogue().into_iter().find(|tool| tool.name == name);
        let Some(tool) = tool else {
            return Err(ToolError::Invalid(format!(
                "no hay ninguna herramienta llamada {name}"
            )));
        };
        if client.revoked {
            return Err(ToolError::Denied(
                "este cliente ya no tiene acceso".to_owned(),
            ));
        }
        if tool.level > client.level {
            return Err(ToolError::Denied(format!(
                "{name} necesita el nivel «{}» y este cliente tiene «{}»",
                tool.level.as_str(),
                client.level.as_str()
            )));
        }
        let (calls, changes) = store.recent_calls(client)?;
        if calls >= CALLS_PER_MINUTE || (tool.level > Level::Read && changes >= CHANGES_PER_MINUTE)
        {
            return Err(ToolError::Busy);
        }
        run(store, client, name, args)
    })();
    match result {
        Ok((outcome, detail)) => {
            let state = if matches!(outcome, Outcome::Pending { .. }) {
                "pending"
            } else {
                "ok"
            };
            store.audit(client, name, &detail, state)?;
            Ok(outcome)
        }
        Err(error) => {
            store.audit(client, name, &error.to_string(), error.outcome())?;
            Err(error)
        }
    }
}

/// Ejecuta lo que el usuario acaba de confirmar.
///
/// `approval` debe venir de [`Store::resolve_approval`], que garantiza que
/// cada petición se confirma una sola vez.
pub fn perform(store: &mut Store, approval: &Approval) -> ToolResult<Approved> {
    match approval.action.as_str() {
        "send_draft" => Ok(Approved::Send {
            draft_id: integer(&approval.payload, "draft")?,
        }),
        "trash" => {
            let thread_id = integer(&approval.payload, "thread")?;
            let account_id = text(&approval.payload, "account")?.to_owned();
            let copies = store.thread_messages(thread_id)?;
            for (folder_id, uids) in by_folder(&copies) {
                store.enqueue_trash(&account_id, folder_id, &uids)?;
            }
            Ok(Approved::Queued(vec![account_id]))
        }
        other => Err(ToolError::Invalid(format!("no se sabe ejecutar {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime;
    use crate::permit::{ClientKind, Scope};
    use crate::store::RemoteState;

    const A: &str = "a";

    /// Una cuenta con bandeja, archivo, papelera y dos hilos en la bandeja.
    fn mailbox() -> (Store, i64, i64) {
        let mut store = Store::open_in_memory().unwrap();
        store.upsert_account(A, "ana@cuelebre.test", "Ana").unwrap();
        store
            .upsert_account("b", "otra@cuelebre.test", "Otra")
            .unwrap();
        let inbox = store
            .upsert_folder(A, "INBOX", Some("/"), Some(FolderRole::Inbox), true)
            .unwrap();
        let archive = store
            .upsert_folder(A, "Archivo", Some("/"), Some(FolderRole::Archive), true)
            .unwrap();
        store
            .upsert_folder(A, "Papelera", Some("/"), Some(FolderRole::Trash), true)
            .unwrap();
        let other = store
            .upsert_folder("b", "INBOX", Some("/"), Some(FolderRole::Inbox), true)
            .unwrap();
        let mail = |from: &str, subject: &str, id: &str, body: &str| {
            format!(
                "From: {from}\r\nTo: ana@cuelebre.test\r\nSubject: {subject}\r\n\
                 Date: Mon, 02 Mar 2026 10:00:00 +0000\r\nMessage-ID: <{id}@x>\r\n\r\n{body}\r\n"
            )
        };
        let mut add = |account: &str, folder: i64, uid: u32, raw: String| {
            let parsed = mime::parse(account, raw.as_bytes()).unwrap();
            let state = RemoteState {
                uid,
                size: 100,
                ..RemoteState::default()
            };
            store
                .upsert_message(account, folder, &state, &parsed, true)
                .unwrap();
        };
        add(
            A,
            inbox,
            1,
            mail(
                "Luis <luis@proveedor.example>",
                "Plazos de entrega",
                "m1",
                "Entregamos el día 12.\n\n> ¿Cuándo llega?",
            ),
        );
        add(
            A,
            inbox,
            2,
            mail(
                "avisos@banco.example",
                "Tu extracto",
                "m2",
                "Saldo: 1.234 euros",
            ),
        );
        add(
            "b",
            other,
            1,
            mail("x@y.example", "De otra cuenta, plazos", "m3", "plazos"),
        );
        (store, inbox, archive)
    }

    fn agent(level: Level, scope: Scope) -> Client {
        Client {
            id: None,
            name: "Agente".into(),
            kind: ClientKind::Agent,
            level,
            scope,
            created_at: 0,
            last_seen: None,
            revoked: false,
        }
    }

    fn value(outcome: Outcome) -> Value {
        match outcome {
            Outcome::Done { value, .. } => value,
            other => panic!("{other:?}"),
        }
    }

    fn thread_of(store: &Store, subject: &str) -> i64 {
        store
            .threads(A, None, 50, 0)
            .unwrap()
            .into_iter()
            .find(|thread| thread.subject == subject)
            .unwrap()
            .id
    }

    #[test]
    fn a_client_sees_only_what_its_scope_covers() {
        let (mut store, ..) = mailbox();
        let all = agent(Level::Read, Scope::default());
        let found = value(call(&mut store, &all, "search", &json!({"query": "plazos"})).unwrap());
        assert_eq!(found.as_array().unwrap().len(), 2);

        let scoped = agent(
            Level::Read,
            Scope {
                accounts: Some(vec![A.into()]),
                denied_senders: vec!["banco.example".into()],
                ..Scope::default()
            },
        );
        let found =
            value(call(&mut store, &scoped, "search", &json!({"query": "plazos"})).unwrap());
        assert_eq!(found.as_array().unwrap().len(), 1);
        assert_eq!(found[0]["subject"], "Plazos de entrega");
        assert_eq!(found[0]["from"][0], "Luis <luis@proveedor.example>");
        assert_eq!(
            value(call(&mut store, &scoped, "list_accounts", &json!({})).unwrap())
                .as_array()
                .unwrap()
                .len(),
            1
        );
        // Ni buscando ni pidiéndolo por su número llega al correo excluido.
        assert!(
            value(call(&mut store, &scoped, "search", &json!({"query": "extracto"})).unwrap())
                .as_array()
                .unwrap()
                .is_empty()
        );
        let bank = thread_of(&store, "Tu extracto");
        assert!(matches!(
            call(&mut store, &scoped, "read_thread", &json!({"thread": bank})),
            Err(ToolError::NotFound(_))
        ));
        assert!(matches!(
            call(
                &mut store,
                &scoped,
                "list_folders",
                &json!({"account": "b"})
            ),
            Err(ToolError::NotFound(_))
        ));
        assert_eq!(
            value(call(&mut store, &scoped, "list_threads", &json!({"account": A})).unwrap())
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn reading_gives_the_authors_own_words() {
        let (mut store, inbox, _) = mailbox();
        let client = agent(Level::Read, Scope::default());
        let thread = thread_of(&store, "Plazos de entrega");
        let read = value(
            call(
                &mut store,
                &client,
                "read_thread",
                &json!({"thread": thread}),
            )
            .unwrap(),
        );
        assert_eq!(read["messages"][0]["text"], "Entregamos el día 12.");
        assert_eq!(read["messages"][0]["date"], "2026-03-02 10:00");
        assert_eq!(read["messages"][0]["folder"], inbox);
        let full = value(
            call(
                &mut store,
                &client,
                "read_thread",
                &json!({"thread": thread, "full": true}),
            )
            .unwrap(),
        );
        assert!(
            full["messages"][0]["text"]
                .as_str()
                .unwrap()
                .contains("¿Cuándo llega?")
        );
    }

    #[test]
    fn each_level_reaches_only_so_far_and_everything_is_logged() {
        let (mut store, inbox, archive) = mailbox();
        let thread = thread_of(&store, "Plazos de entrega");
        let reader = agent(Level::Read, Scope::default());
        for (tool, args) in [
            ("create_draft", json!({"account": A, "text": "x"})),
            ("archive", json!({"thread": thread})),
            ("send_draft", json!({"draft": 1})),
            ("trash", json!({"thread": thread})),
        ] {
            assert!(
                matches!(
                    call(&mut store, &reader, tool, &args),
                    Err(ToolError::Denied(_))
                ),
                "{tool}"
            );
        }
        assert_eq!(available(&reader).len(), 6);
        assert_eq!(available(&agent(Level::Drafts, Scope::default())).len(), 7);
        assert_eq!(
            available(&agent(Level::Send, Scope::default())).len(),
            catalogue().len()
        );

        let helper = agent(Level::Reversible, Scope::default());
        call(
            &mut store,
            &helper,
            "mark",
            &json!({"thread": thread, "read": true, "flagged": true}),
        )
        .unwrap();
        assert!(store.thread_messages(thread).unwrap()[0].flags.flagged);
        assert!(matches!(
            call(&mut store, &helper, "mark", &json!({"thread": thread})),
            Err(ToolError::Invalid(_))
        ));
        // Borrar pide más nivel que lo que se puede deshacer.
        assert!(matches!(
            call(&mut store, &helper, "trash", &json!({"thread": thread})),
            Err(ToolError::Denied(_))
        ));
        let Outcome::Done { value, touched } =
            call(&mut store, &helper, "archive", &json!({"thread": thread})).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            (value["done"].as_bool(), touched),
            (Some(true), vec![A.to_owned()])
        );
        // Sale de la bandeja ya; al archivo llega cuando el servidor lo confirma.
        assert_eq!(store.threads(A, Some(inbox), 10, 0).unwrap().len(), 1);
        let queued = store.tasks(A, 10).unwrap();
        assert!(queued.iter().any(|task| matches!(task.kind, TaskKind::Move { destination_id, .. } if destination_id == archive)));
        assert!(matches!(
            call(&mut store, &helper, "inventada", &json!({})),
            Err(ToolError::Invalid(_))
        ));

        let log = store.audit_log(None, 50).unwrap();
        assert_eq!(
            log.iter().filter(|entry| entry.outcome == "denied").count(),
            5
        );
        assert!(log.iter().any(|entry| entry.action == "archive"
            && entry.outcome == "ok"
            && entry.detail.contains("Plazos de entrega")));
    }

    #[test]
    fn drafts_are_saved_but_sending_and_trashing_wait_for_the_user() {
        let (mut store, inbox, _) = mailbox();
        let thread = thread_of(&store, "Plazos de entrega");
        let client = agent(Level::Send, Scope::default());
        let message = store.thread_messages(thread).unwrap()[0].id;
        let Outcome::Done { value, touched } = call(
            &mut store,
            &client,
            "create_draft",
            &json!({"account": A, "text": "De acuerdo, gracias.", "reply_to": message}),
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(touched, [A]);
        let draft = store
            .draft(value["draft"].as_i64().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(draft.content.subject, "Re: Plazos de entrega");
        assert_eq!(draft.content.to[0].email, "luis@proveedor.example");
        assert_eq!(draft.content.in_reply_to.as_deref(), Some("m1@x"));
        assert_eq!(store.due_drafts(A).unwrap(), [draft.id]);

        assert!(matches!(
            call(
                &mut store,
                &client,
                "create_draft",
                &json!({"account": A, "text": "x", "to": ["no es una dirección"]})
            ),
            Err(ToolError::Invalid(_))
        ));

        // Enviar no envía: deja una petición con todo lo que el usuario debe ver.
        let Outcome::Pending { approval, summary } = call(
            &mut store,
            &client,
            "send_draft",
            &json!({"draft": draft.id}),
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(
            summary,
            "Enviar «Re: Plazos de entrega» a luis@proveedor.example desde ana@cuelebre.test"
        );
        assert!(store.draft(draft.id).unwrap().is_some());
        let pending = store.pending_approvals().unwrap();
        assert_eq!(pending[0].payload["text"], "De acuerdo, gracias.");
        let approved = store.resolve_approval(approval, true).unwrap().unwrap();
        assert_eq!(
            perform(&mut store, &approved).unwrap(),
            Approved::Send { draft_id: draft.id }
        );

        // Borrar tampoco borra hasta que se confirma.
        let Outcome::Pending { approval, .. } =
            call(&mut store, &client, "trash", &json!({"thread": thread})).unwrap()
        else {
            panic!()
        };
        assert_eq!(store.threads(A, Some(inbox), 10, 0).unwrap().len(), 2);
        let rejected = store.resolve_approval(approval, false).unwrap().unwrap();
        assert_eq!(rejected.state, "rejected");
        let Outcome::Pending { approval, .. } =
            call(&mut store, &client, "trash", &json!({"thread": thread})).unwrap()
        else {
            panic!()
        };
        let approved = store.resolve_approval(approval, true).unwrap().unwrap();
        assert_eq!(
            perform(&mut store, &approved).unwrap(),
            Approved::Queued(vec![A.to_owned()])
        );
        assert_eq!(store.threads(A, Some(inbox), 10, 0).unwrap().len(), 1);
    }

    #[test]
    fn a_client_that_asks_too_fast_is_told_to_wait() {
        let (mut store, ..) = mailbox();
        let thread = thread_of(&store, "Plazos de entrega");
        let client = agent(Level::Reversible, Scope::default());
        for _ in 0..CHANGES_PER_MINUTE {
            call(
                &mut store,
                &client,
                "mark",
                &json!({"thread": thread, "read": true}),
            )
            .unwrap();
        }
        assert!(matches!(
            call(
                &mut store,
                &client,
                "mark",
                &json!({"thread": thread, "read": true})
            ),
            Err(ToolError::Busy)
        ));
        // Leer sigue pudiendo, hasta su propio tope.
        call(&mut store, &client, "list_accounts", &json!({})).unwrap();
        // Y otro cliente no paga por este.
        let mut other = agent(Level::Reversible, Scope::default());
        other.name = "Otro".into();
        call(
            &mut store,
            &other,
            "mark",
            &json!({"thread": thread, "read": false}),
        )
        .unwrap();
    }
}
