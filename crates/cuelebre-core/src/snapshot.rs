// SPDX-License-Identifier: GPL-3.0-only

//! Copia de los mensajes que una tarea quita de una carpeta, para devolverlos
//! tal como estaban si se deshace. No hace falta conexión.

use std::collections::BTreeMap;

use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::store::{StoreError, assign_thread};

type Result<T> = std::result::Result<T, StoreError>;
type Row = Map<String, Value>;

/// Tablas con datos de un mensaje y la columna que apunta a él. Una tabla nueva
/// que dependa de `message` tiene que añadirse aquí.
const RELATED: &[(&str, &str)] = &[
    ("message_reference", "message_pk"),
    ("message_body", "message_pk"),
    ("attachment", "message_pk"),
    ("message_label", "message_pk"),
    ("message_fts", "rowid"),
];

/// Un mensaje guardado, con todo lo que depende de él.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    message: Row,
    related: BTreeMap<String, Vec<Row>>,
}

fn rows(conn: &Connection, table: &str, key: &str, id: i64) -> Result<Vec<Row>> {
    let mut statement = conn.prepare(&format!("SELECT * FROM {table} WHERE {key} = ?1"))?;
    let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let mut found = Vec::new();
    let mut cursor = statement.query([id])?;
    while let Some(row) = cursor.next()? {
        let mut copy = Row::new();
        for (index, name) in names.iter().enumerate() {
            let value = match row.get_ref(index)? {
                ValueRef::Integer(number) => Value::from(number),
                ValueRef::Real(number) => Value::from(number),
                ValueRef::Text(_) => Value::from(row.get::<_, String>(index)?),
                // El esquema no guarda datos binarios.
                ValueRef::Null | ValueRef::Blob(_) => Value::Null,
            };
            copy.insert(name.clone(), value);
        }
        found.push(copy);
    }
    Ok(found)
}

fn insert(conn: &Connection, table: &str, row: &Row) -> Result<()> {
    let columns: Vec<String> = row.keys().map(|name| format!("\"{name}\"")).collect();
    let marks = vec!["?"; row.len()].join(", ");
    let values = row.values().map(|value| match value {
        Value::Number(number) => number.as_i64().map_or_else(
            || number.as_f64().map_or(SqlValue::Null, SqlValue::Real),
            SqlValue::Integer,
        ),
        Value::String(text) => SqlValue::Text(text.clone()),
        _ => SqlValue::Null,
    });
    conn.execute(
        &format!(
            "INSERT INTO {table} ({}) VALUES ({marks})",
            columns.join(", ")
        ),
        params_from_iter(values),
    )?;
    Ok(())
}

/// Copia los mensajes de una carpeta con esos UID. Los que no están se omiten.
pub(crate) fn take(conn: &Connection, folder_id: i64, uids: &[u32]) -> Result<Vec<Snapshot>> {
    let mut snapshots = Vec::new();
    for uid in uids {
        let id: Option<i64> = conn
            .query_row(
                "SELECT id FROM message WHERE folder_id = ?1 AND uid = ?2",
                params![folder_id, uid],
                |row| row.get(0),
            )
            .optional()?;
        let Some(id) = id else { continue };
        let mut related = BTreeMap::new();
        for (table, key) in RELATED {
            related.insert((*table).to_owned(), rows(conn, table, key, id)?);
        }
        for message in rows(conn, "message", "id", id)? {
            snapshots.push(Snapshot {
                message,
                related: std::mem::take(&mut related),
            });
        }
    }
    Ok(snapshots)
}

/// Devuelve los mensajes a su carpeta y dice en qué hilos han quedado.
///
/// El hilo se vuelve a calcular: si se quedó vacío se borró, y su identificador
/// puede ser ya de otro.
pub(crate) fn restore(conn: &Connection, snapshots: &[Snapshot]) -> Result<Vec<i64>> {
    let mut threads = Vec::new();
    for snapshot in snapshots {
        let mut message = snapshot.message.clone();
        let text = |name: &str| message.get(name).and_then(Value::as_str);
        let number = |name: &str| message.get(name).and_then(Value::as_i64);
        let account_id = text("account_id").unwrap_or_default().to_owned();
        let stable_id = text("stable_id").unwrap_or_default().to_owned();
        let message_id = text("message_id").map(str::to_owned);
        // Puede haber vuelto ya con una sincronización.
        let present: Option<Option<i64>> = conn
            .query_row(
                "SELECT thread_id FROM message WHERE folder_id = ?1 AND uid = ?2",
                params![number("folder_id"), number("uid")],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(thread_id) = present {
            threads.extend(thread_id);
            continue;
        }
        // Conserva su identificador, salvo que mientras tanto lo haya ocupado otro.
        let taken: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM message WHERE id = ?1)",
            [number("id")],
            |row| row.get(0),
        )?;
        if taken {
            message.remove("id");
        }
        message.insert("thread_id".to_owned(), Value::Null);
        insert(conn, "message", &message)?;
        let id = conn.last_insert_rowid();
        for (table, key) in RELATED {
            for row in snapshot.related.get(*table).into_iter().flatten() {
                let mut row = row.clone();
                row.remove("id");
                row.insert((*key).to_owned(), Value::from(id));
                insert(conn, table, &row)?;
            }
        }
        threads.push(assign_thread(
            conn,
            &account_id,
            id,
            &stable_id,
            message_id.as_deref(),
        )?);
    }
    // Un mensaje puede haber unido hilos anteriores: solo valen los que quedan.
    threads.sort_unstable();
    threads.dedup();
    let mut alive = Vec::new();
    for id in threads {
        if conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM thread WHERE id = ?1)",
            [id],
            |row| row.get(0),
        )? {
            alive.push(id);
        }
    }
    Ok(alive)
}
