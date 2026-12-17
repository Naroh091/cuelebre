// SPDX-License-Identifier: GPL-3.0-only

//! Borradores: lo que se está escribiendo y aún no se ha enviado.
//!
//! Un borrador se guarda aquí mientras se escribe, con sus adjuntos, y sale
//! después hacia la carpeta de borradores del servidor. IMAP no permite editar
//! un mensaje: cada versión se sube entera, con su propio `Message-ID`, y luego
//! se borra la anterior. Se anotan todos los `Message-ID` que pueden haber
//! llegado al servidor, también antes de saber si llegaron, para que un corte a
//! medias no deje copias sueltas.
//!
//! Cuando el borrador no está abierto y su última versión ya figura entre los
//! mensajes sincronizados, la copia del servidor es la buena y esta se borra.

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::model::Address;
use crate::store::{Store, StoreError, delete_messages_in};

type Result<T> = std::result::Result<T, StoreError>;

/// Cómo empezó el mensaje.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DraftMode {
    #[default]
    New,
    Reply,
    ReplyAll,
    Forward,
}

/// Lo que se ha escrito. Las direcciones pueden estar a medias.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftContent {
    pub mode: DraftMode,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub subject: String,
    pub text: String,
    /// El mismo texto con formato, sin las etiquetas `html` ni `body`.
    pub html: Option<String>,
    /// `Message-ID` del mensaje al que se responde, sin `<` ni `>`.
    pub in_reply_to: Option<String>,
    /// Cadena de `Message-ID` del hilo, del más antiguo al más reciente.
    pub references: Vec<String>,
}

/// Un adjunto de un borrador, sin su contenido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftAttachment {
    pub id: i64,
    pub filename: String,
    pub content_type: String,
    pub size: u64,
    /// Si es una imagen del texto, con qué nombre (`cid:`) se refiere a ella.
    pub content_id: Option<String>,
}

/// Un borrador guardado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub id: i64,
    pub account_id: String,
    pub content: DraftContent,
    pub attachments: Vec<DraftAttachment>,
    /// Crece con cada cambio.
    pub revision: i64,
    /// Enviado o descartado: solo falta borrar sus copias del servidor.
    pub closed: bool,
    /// Segundos Unix.
    pub updated_at: i64,
}

/// Un borrador del servidor, listo para abrirlo con [`Store::import_draft`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDraft {
    pub account_id: String,
    pub content: DraftContent,
    pub message_id: Option<String>,
    /// Se escribió en otro programa: puede traer formato que aquí se pierda.
    pub foreign: bool,
}

/// Contenido de un adjunto que se añade a un borrador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAttachment {
    pub filename: String,
    pub content_type: String,
    /// Ver [`DraftAttachment::content_id`].
    pub content_id: Option<String>,
    pub data: Vec<u8>,
}

/// Marca del HTML que escribe el redactor de Cuelebre.
pub const OWN_HTML_MARK: &str = "data-cuelebre=\"1\"";

fn attachments_in(conn: &Connection, draft_id: i64) -> Result<Vec<DraftAttachment>> {
    let mut statement = conn.prepare(
        "SELECT id, filename, content_type, length(data), content_id FROM draft_attachment
         WHERE draft_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map([draft_id], |row| {
        Ok(DraftAttachment {
            id: row.get(0)?,
            filename: row.get(1)?,
            content_type: row.get(2)?,
            size: row.get::<_, i64>(3)? as u64,
            content_id: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn draft_in(conn: &Connection, id: i64) -> Result<Option<Draft>> {
    let row = conn
        .query_row(
            "SELECT account_id, content, revision, closed, updated_at FROM draft WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?;
    let Some((account_id, content, revision, closed, updated_at)) = row else {
        return Ok(None);
    };
    Ok(Some(Draft {
        id,
        account_id,
        content: serde_json::from_str(&content)?,
        attachments: attachments_in(conn, id)?,
        revision,
        closed,
        updated_at,
    }))
}

fn insert_attachment(
    conn: &Connection,
    draft_id: i64,
    attachment: &NewAttachment,
) -> Result<DraftAttachment> {
    conn.execute(
        "INSERT INTO draft_attachment (draft_id, filename, content_type, data, content_id)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            draft_id,
            attachment.filename,
            attachment.content_type,
            attachment.data,
            attachment.content_id
        ],
    )?;
    Ok(DraftAttachment {
        id: conn.last_insert_rowid(),
        filename: attachment.filename.clone(),
        content_type: attachment.content_type.clone(),
        size: attachment.data.len() as u64,
        content_id: attachment.content_id.clone(),
    })
}

fn copies_in(conn: &Connection, draft_id: i64) -> Result<Vec<String>> {
    let mut statement =
        conn.prepare("SELECT message_id FROM draft_copy WHERE draft_id = ?1 ORDER BY rowid")?;
    let rows = statement.query_map([draft_id], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Marca un borrador como terminado y quita de la vista sus copias.
fn discard_in(conn: &Connection, id: i64) -> Result<()> {
    let Some(draft) = draft_in(conn, id)? else {
        return Ok(());
    };
    let copies = copies_in(conn, id)?;
    for message_id in &copies {
        let mut statement = conn.prepare(
            "SELECT m.folder_id, m.uid FROM message m JOIN folder f ON f.id = m.folder_id
             WHERE m.account_id = ?1 AND m.message_id = ?2 AND (m.draft = 1 OR f.role = 'drafts')",
        )?;
        let found: Vec<(i64, u32)> = statement
            .query_map(params![draft.account_id, message_id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (folder_id, uid) in found {
            delete_messages_in(conn, folder_id, &[uid])?;
        }
    }
    if copies.is_empty() {
        conn.execute("DELETE FROM draft WHERE id = ?1", [id])?;
    } else {
        // Los adjuntos ya no hacen falta y pueden ocupar mucho.
        conn.execute("DELETE FROM draft_attachment WHERE draft_id = ?1", [id])?;
        conn.execute(
            "UPDATE draft SET closed = 1, open = 0, updated_at = unixepoch() WHERE id = ?1",
            [id],
        )?;
    }
    Ok(())
}

/// Borra los borradores que ya no aportan nada sobre lo que hay en el servidor.
fn remove_finished_in(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM draft WHERE
             (closed = 1 AND NOT EXISTS (SELECT 1 FROM draft_copy c WHERE c.draft_id = draft.id))
          -- Se abrió uno del servidor que no tiene Message-ID y no se cambió nada.
          OR (closed = 0 AND open = 0 AND synced_revision = revision AND message_id IS NULL)
          OR (closed = 0 AND open = 0 AND synced_revision = revision
              AND (SELECT count(*) FROM draft_copy c WHERE c.draft_id = draft.id) = 1
              AND EXISTS (SELECT 1 FROM message m WHERE m.account_id = draft.account_id
                                                    AND m.message_id = draft.message_id))",
        [],
    )?;
    Ok(())
}

impl Store {
    /// Guarda lo escrito y deja el borrador abierto. Sin `id`, o si ese
    /// borrador ya no existe, crea uno. Devuelve el identificador, que cambia si
    /// se ha pasado a otra cuenta un borrador que ya estaba en el servidor.
    ///
    /// Un borrador que ya existe conserva sus cabeceras de hilo.
    pub fn save_draft(
        &mut self,
        id: Option<i64>,
        account_id: &str,
        content: &DraftContent,
    ) -> Result<i64> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let previous = match id {
            Some(id) => draft_in(&tx, id)?.filter(|draft| !draft.closed),
            None => None,
        };
        let insert = |content: &DraftContent| -> Result<i64> {
            tx.execute(
                "INSERT INTO draft (account_id, content) VALUES (?1, ?2)",
                params![account_id, serde_json::to_string(content)?],
            )?;
            Ok(tx.last_insert_rowid())
        };
        let id = match previous {
            None => insert(content)?,
            Some(draft) if draft.account_id == account_id => {
                let content = DraftContent {
                    in_reply_to: draft.content.in_reply_to,
                    references: draft.content.references,
                    ..content.clone()
                };
                tx.execute(
                    "UPDATE draft SET content = ?2, revision = revision + 1, open = 1,
                                      updated_at = unixepoch() WHERE id = ?1",
                    params![draft.id, serde_json::to_string(&content)?],
                )?;
                draft.id
            }
            // En otra cuenta es otro borrador: el primero se borra de donde esté.
            Some(draft) => {
                let moved = insert(content)?;
                tx.execute(
                    "UPDATE draft_attachment SET draft_id = ?2 WHERE draft_id = ?1",
                    [draft.id, moved],
                )?;
                discard_in(&tx, draft.id)?;
                moved
            }
        };
        tx.commit()?;
        Ok(id)
    }

    /// Abre para editarlo un borrador que está en el servidor. Mientras no se
    /// cambie nada, la copia del servidor no se toca.
    pub fn import_draft(
        &mut self,
        account_id: &str,
        content: &DraftContent,
        attachments: &[NewAttachment],
        message_id: Option<&str>,
    ) -> Result<i64> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO draft (account_id, content, synced_revision, message_id)
             VALUES (?1, ?2, 1, ?3)",
            params![account_id, serde_json::to_string(content)?, message_id],
        )?;
        let id = tx.last_insert_rowid();
        for attachment in attachments {
            insert_attachment(&tx, id, attachment)?;
        }
        if let Some(message_id) = message_id {
            tx.execute(
                "INSERT INTO draft_copy (draft_id, message_id) VALUES (?1, ?2)",
                params![id, message_id],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Un borrador por su identificador.
    pub fn draft(&self, id: i64) -> Result<Option<Draft>> {
        draft_in(&self.conn, id)
    }

    /// Vuelve a abrir un borrador de este equipo. `None` si ya no existe.
    pub fn reopen_draft(&self, id: i64) -> Result<Option<Draft>> {
        self.conn.execute(
            "UPDATE draft SET open = 1 WHERE id = ?1 AND closed = 0",
            [id],
        )?;
        Ok(self.draft(id)?.filter(|draft| !draft.closed))
    }

    /// Borrador local del que un mensaje del servidor es una copia, si lo hay.
    pub fn draft_of_message(&self, message_pk: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT d.id FROM message m
                 JOIN draft_copy c ON c.message_id = m.message_id
                 JOIN draft d ON d.id = c.draft_id AND d.account_id = m.account_id
                 WHERE m.id = ?1 AND d.closed = 0",
                [message_pk],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Lee como borrador un mensaje sincronizado. `None` si ya no existe o no
    /// es un borrador.
    pub fn remote_draft(&self, message_pk: i64) -> Result<Option<RemoteDraft>> {
        let row = self
            .conn
            .query_row(
                "SELECT m.subject, m.to_json, m.cc_json, m.bcc_json, b.text, b.html
                 FROM message m JOIN folder f ON f.id = m.folder_id
                 LEFT JOIN message_body b ON b.message_pk = m.id
                 WHERE m.id = ?1 AND (m.draft = 1 OR f.role = 'drafts')",
                [message_pk],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        [row.get(1)?, row.get(2)?, row.get::<_, String>(3)?],
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((subject, lists, text, html)) = row else {
            return Ok(None);
        };
        let Some(context) = self.reply_context(message_pk)? else {
            return Ok(None);
        };
        // La cadena acaba en el propio borrador: lo anterior es a quién responde.
        let mut references = context.references;
        references.retain(|id| Some(id) != context.message_id.as_ref());
        let [to, cc, bcc] = lists.map(|list| serde_json::from_str(&list).unwrap_or_default());
        let text = text.unwrap_or_default().replace("\r\n", "\n");
        Ok(Some(RemoteDraft {
            account_id: context.account_id,
            message_id: context.message_id,
            foreign: html
                .as_ref()
                .is_some_and(|html| !html.contains(OWN_HTML_MARK)),
            content: DraftContent {
                mode: if references.is_empty() {
                    DraftMode::New
                } else {
                    DraftMode::Reply
                },
                to,
                cc,
                bcc,
                subject,
                // Los mensajes acaban en un salto de línea que nadie escribió.
                text: text.strip_suffix('\n').unwrap_or(&text).to_owned(),
                html,
                in_reply_to: references.last().cloned(),
                references,
            },
        }))
    }

    /// Borradores que solo están en este equipo: ninguna de sus copias figura
    /// todavía entre los mensajes sincronizados. Del más reciente al más antiguo.
    pub fn unsynced_drafts(&self, account_id: &str) -> Result<Vec<Draft>> {
        let ids: Vec<i64> = self
            .conn
            .prepare(
                "SELECT id FROM draft WHERE account_id = ?1 AND closed = 0
                   AND NOT EXISTS (
                       SELECT 1 FROM draft_copy c JOIN message m
                         ON m.message_id = c.message_id AND m.account_id = draft.account_id
                        WHERE c.draft_id = draft.id)
                 ORDER BY updated_at DESC, id DESC",
            )?
            .query_map([account_id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut drafts = Vec::new();
        for id in ids {
            drafts.extend(self.draft(id)?);
        }
        Ok(drafts)
    }

    /// Añade un adjunto. Devuelve `None` si el borrador ya no está abierto a cambios.
    pub fn add_draft_attachment(
        &mut self,
        draft_id: i64,
        attachment: &NewAttachment,
    ) -> Result<Option<DraftAttachment>> {
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE draft SET revision = revision + 1, updated_at = unixepoch()
             WHERE id = ?1 AND closed = 0",
            [draft_id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        let added = insert_attachment(&tx, draft_id, attachment)?;
        tx.commit()?;
        Ok(Some(added))
    }

    /// Quita un adjunto.
    pub fn remove_draft_attachment(&mut self, draft_id: i64, attachment_id: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let removed = tx.execute(
            "DELETE FROM draft_attachment WHERE id = ?1 AND draft_id = ?2",
            [attachment_id, draft_id],
        )? > 0;
        if removed {
            tx.execute(
                "UPDATE draft SET revision = revision + 1, updated_at = unixepoch() WHERE id = ?1",
                [draft_id],
            )?;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// Adjuntos de un borrador con su contenido.
    pub fn draft_attachment_contents(&self, draft_id: i64) -> Result<Vec<NewAttachment>> {
        let mut statement = self.conn.prepare(
            "SELECT filename, content_type, data, content_id FROM draft_attachment
             WHERE draft_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map([draft_id], |row| {
            Ok(NewAttachment {
                filename: row.get(0)?,
                content_type: row.get(1)?,
                data: row.get(2)?,
                content_id: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Contenido y tipo de un adjunto de un borrador.
    pub fn draft_attachment_data(
        &self,
        draft_id: i64,
        attachment_id: i64,
    ) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT data FROM draft_attachment WHERE id = ?1 AND draft_id = ?2",
                [attachment_id, draft_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Deja que la versión actual suba al servidor, sin cerrar el borrador.
    pub fn release_draft(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE draft SET ready_revision = revision WHERE id = ?1 AND closed = 0",
            [id],
        )?;
        Ok(())
    }

    /// Deja de editar un borrador y lo conserva.
    pub fn close_draft(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE draft SET open = 0, ready_revision = revision WHERE id = ?1 AND closed = 0",
            [id],
        )?;
        remove_finished_in(&self.conn)
    }

    /// Al arrancar no hay nada abierto: lo que quedó a medias se conserva y sube.
    pub fn close_all_drafts(&self) -> Result<()> {
        self.conn.execute(
            "UPDATE draft SET open = 0, ready_revision = revision WHERE closed = 0",
            [],
        )?;
        remove_finished_in(&self.conn)
    }

    /// Se ha enviado o ya no se quiere: desaparece de aquí y, en la próxima
    /// sincronización, del servidor.
    pub fn discard_draft(&mut self, id: i64) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        discard_in(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Borradores de una cuenta con algo que subir o borrar en el servidor.
    pub fn due_drafts(&self, account_id: &str) -> Result<Vec<i64>> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM draft WHERE account_id = ?1
               AND (closed = 1 OR ready_revision > synced_revision
                    OR (SELECT count(*) FROM draft_copy c WHERE c.draft_id = draft.id) > 1)
             ORDER BY id",
        )?;
        let rows = statement.query_map([account_id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Anota que se va a subir la versión actual con ese `Message-ID` y la
    /// devuelve. `None` si no hay nada que subir.
    pub fn begin_draft_upload(&mut self, id: i64, message_id: &str) -> Result<Option<Draft>> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let due: bool = tx
            .query_row(
                "SELECT closed = 0 AND ready_revision > synced_revision FROM draft WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(false);
        if !due {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO draft_copy (draft_id, message_id) VALUES (?1, ?2)",
            params![id, message_id],
        )?;
        let draft = draft_in(&tx, id)?;
        tx.commit()?;
        Ok(draft)
    }

    /// Anota que esa versión ya está en el servidor.
    pub fn finish_draft_upload(&self, id: i64, revision: i64, message_id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE draft SET synced_revision = ?2, message_id = ?3 WHERE id = ?1",
            params![id, revision, message_id],
        )?;
        Ok(())
    }

    /// El servidor ha rechazado esa versión: no se vuelve a intentar hasta que
    /// el borrador cambie o se abra de nuevo la aplicación.
    pub fn reject_draft_upload(&self, id: i64, message_id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE draft SET ready_revision = synced_revision WHERE id = ?1",
            [id],
        )?;
        self.forget_draft_copy(id, message_id)
    }

    /// Copias de un borrador que sobran en el servidor: todas si está terminado
    /// y, si no, las que no son la última que subió.
    pub fn stale_draft_copies(&self, id: i64) -> Result<Vec<String>> {
        let mut statement = self.conn.prepare(
            "SELECT c.message_id FROM draft_copy c JOIN draft d ON d.id = c.draft_id
             WHERE d.id = ?1 AND (d.closed = 1 OR c.message_id IS NOT d.message_id)
             ORDER BY c.rowid",
        )?;
        let rows = statement.query_map([id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Una copia ya no está en el servidor.
    pub fn forget_draft_copy(&self, id: i64, message_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM draft_copy WHERE draft_id = ?1 AND message_id = ?2",
            params![id, message_id],
        )?;
        Ok(())
    }

    /// Borra los borradores locales que ya no hacen falta.
    pub fn remove_finished_drafts(&self) -> Result<()> {
        remove_finished_in(&self.conn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime;
    use crate::model::{FolderRole, MessageFlags};
    use crate::store::RemoteState;

    const ACCOUNT: &str = "ana@cuelebre.test";

    fn store() -> Store {
        let store = Store::open_in_memory().unwrap();
        store.upsert_account(ACCOUNT, ACCOUNT, "").unwrap();
        store
            .upsert_folder(ACCOUNT, "Drafts", Some("/"), Some(FolderRole::Drafts), true)
            .unwrap();
        store
    }

    fn content(text: &str) -> DraftContent {
        DraftContent {
            text: text.to_owned(),
            ..DraftContent::default()
        }
    }

    fn file(name: &str) -> NewAttachment {
        NewAttachment {
            filename: name.to_owned(),
            content_type: "text/plain".to_owned(),
            content_id: None,
            data: b"hola".to_vec(),
        }
    }

    #[test]
    fn formatted_text_and_its_images_survive() {
        let mut store = store();
        let html = format!("<div {OWN_HTML_MARK}><p>Hola <b>Bea</b></p></div>");
        let written = DraftContent {
            html: Some(html.clone()),
            ..content("Hola Bea")
        };
        let id = store.save_draft(None, ACCOUNT, &written).unwrap();
        let image = NewAttachment {
            content_id: Some("a@cuelebre".into()),
            ..file("foto.png")
        };
        let added = store.add_draft_attachment(id, &image).unwrap().unwrap();
        let draft = store.draft(id).unwrap().unwrap();
        assert_eq!(draft.content.html, Some(html));
        assert_eq!(
            draft.attachments[0].content_id.as_deref(),
            Some("a@cuelebre")
        );
        assert_eq!(store.draft_attachment_contents(id).unwrap(), [image]);
        assert_eq!(
            store.draft_attachment_data(id, added.id).unwrap().unwrap(),
            b"hola"
        );
        assert_eq!(store.draft_attachment_data(id + 1, added.id).unwrap(), None);
        // Los borradores guardados antes de que hubiera formato se siguen leyendo.
        let old: DraftContent = serde_json::from_str(r#"{"mode":"reply","text":"hola"}"#).unwrap();
        assert_eq!(old.html, None);
    }

    /// Como si la sincronización trajera esa versión de la carpeta de borradores.
    fn receive(store: &mut Store, uid: u32, message_id: &str) -> i64 {
        let folder = store.folder_by_path(ACCOUNT, "Drafts").unwrap().unwrap();
        let raw = format!("Message-ID: <{message_id}>\r\nFrom: {ACCOUNT}\r\n\r\nhola\r\n");
        let parsed = mime::parse(ACCOUNT, raw.as_bytes()).unwrap();
        let state = RemoteState {
            uid,
            flags: MessageFlags {
                draft: true,
                ..MessageFlags::default()
            },
            ..RemoteState::default()
        };
        store
            .upsert_message(ACCOUNT, folder.id, &state, &parsed, true)
            .unwrap()
    }

    fn upload(store: &mut Store, id: i64, message_id: &str) {
        let draft = store.begin_draft_upload(id, message_id).unwrap().unwrap();
        store
            .finish_draft_upload(id, draft.revision, message_id)
            .unwrap();
    }

    #[test]
    fn saving_again_updates_the_same_draft_and_keeps_its_thread() {
        let mut store = store();
        let first = DraftContent {
            in_reply_to: Some("a@x.test".into()),
            references: vec!["a@x.test".into()],
            ..content("uno")
        };
        let id = store.save_draft(None, ACCOUNT, &first).unwrap();
        assert_eq!(
            store
                .save_draft(Some(id), ACCOUNT, &content("dos"))
                .unwrap(),
            id
        );
        let draft = store.draft(id).unwrap().unwrap();
        assert_eq!(draft.content.text, "dos");
        assert_eq!(draft.content.in_reply_to.as_deref(), Some("a@x.test"));
        assert_eq!(store.unsynced_drafts(ACCOUNT).unwrap().len(), 1);
        // Mientras se escribe no sale nada hacia el servidor.
        assert!(store.due_drafts(ACCOUNT).unwrap().is_empty());
    }

    #[test]
    fn a_closed_draft_stays_until_its_copy_is_synced() {
        let mut store = store();
        let id = store.save_draft(None, ACCOUNT, &content("uno")).unwrap();
        store.add_draft_attachment(id, &file("a.txt")).unwrap();
        store.close_draft(id).unwrap();
        assert_eq!(store.due_drafts(ACCOUNT).unwrap(), [id]);
        upload(&mut store, id, "v1@x.test");
        store.remove_finished_drafts().unwrap();
        assert_eq!(store.unsynced_drafts(ACCOUNT).unwrap().len(), 1);

        receive(&mut store, 1, "v1@x.test");
        assert!(store.unsynced_drafts(ACCOUNT).unwrap().is_empty());
        store.remove_finished_drafts().unwrap();
        assert!(store.draft(id).unwrap().is_none());
    }

    #[test]
    fn an_open_draft_survives_its_own_upload() {
        let mut store = store();
        let id = store.save_draft(None, ACCOUNT, &content("uno")).unwrap();
        store.release_draft(id).unwrap();
        upload(&mut store, id, "v1@x.test");
        let message = receive(&mut store, 1, "v1@x.test");
        store.remove_finished_drafts().unwrap();
        assert_eq!(store.draft_of_message(message).unwrap(), Some(id));

        // La siguiente versión deja sobrando la primera, aunque falle la subida.
        store
            .save_draft(Some(id), ACCOUNT, &content("dos"))
            .unwrap();
        store.close_draft(id).unwrap();
        store.begin_draft_upload(id, "v2@x.test").unwrap().unwrap();
        assert_eq!(store.stale_draft_copies(id).unwrap(), ["v2@x.test"]);
        upload(&mut store, id, "v3@x.test");
        assert_eq!(
            store.stale_draft_copies(id).unwrap(),
            ["v1@x.test", "v2@x.test"]
        );
    }

    #[test]
    fn a_change_made_during_an_upload_is_uploaded_later() {
        let mut store = store();
        let id = store.save_draft(None, ACCOUNT, &content("uno")).unwrap();
        store.release_draft(id).unwrap();
        let sent = store.begin_draft_upload(id, "v1@x.test").unwrap().unwrap();
        store
            .save_draft(Some(id), ACCOUNT, &content("dos"))
            .unwrap();
        store.close_draft(id).unwrap();
        store
            .finish_draft_upload(id, sent.revision, "v1@x.test")
            .unwrap();
        assert_eq!(store.due_drafts(ACCOUNT).unwrap(), [id]);
    }

    #[test]
    fn discarding_hides_the_copy_at_once_and_waits_for_the_server() {
        let mut store = store();
        let id = store.save_draft(None, ACCOUNT, &content("uno")).unwrap();
        store.release_draft(id).unwrap();
        upload(&mut store, id, "v1@x.test");
        receive(&mut store, 1, "v1@x.test");
        store.discard_draft(id).unwrap();

        let folder = store.folder_by_path(ACCOUNT, "Drafts").unwrap().unwrap();
        assert_eq!(store.message_count(folder.id).unwrap(), 0);
        assert!(store.unsynced_drafts(ACCOUNT).unwrap().is_empty());
        assert_eq!(store.due_drafts(ACCOUNT).unwrap(), [id]);
        assert!(store.begin_draft_upload(id, "v2@x.test").unwrap().is_none());
        assert_eq!(store.stale_draft_copies(id).unwrap(), ["v1@x.test"]);
        store.forget_draft_copy(id, "v1@x.test").unwrap();
        store.remove_finished_drafts().unwrap();
        assert!(store.draft(id).unwrap().is_none());
    }

    #[test]
    fn a_draft_that_never_left_is_discarded_completely() {
        let mut store = store();
        let id = store.save_draft(None, ACCOUNT, &content("uno")).unwrap();
        store.discard_draft(id).unwrap();
        assert!(store.draft(id).unwrap().is_none());
        assert!(store.due_drafts(ACCOUNT).unwrap().is_empty());
    }

    #[test]
    fn an_imported_draft_is_only_uploaded_if_it_changes() {
        let mut store = store();
        receive(&mut store, 1, "fuera@x.test");
        let id = store
            .import_draft(
                ACCOUNT,
                &content("uno"),
                &[file("a.txt")],
                Some("fuera@x.test"),
            )
            .unwrap();
        assert_eq!(store.draft(id).unwrap().unwrap().attachments.len(), 1);
        store.release_draft(id).unwrap();
        assert!(store.due_drafts(ACCOUNT).unwrap().is_empty());
        store.close_draft(id).unwrap();
        assert!(store.draft(id).unwrap().is_none());
        let folder = store.folder_by_path(ACCOUNT, "Drafts").unwrap().unwrap();
        assert_eq!(store.message_count(folder.id).unwrap(), 1);
    }

    #[test]
    fn a_synced_draft_is_read_back_with_its_thread() {
        let mut store = store();
        let folder = store.folder_by_path(ACCOUNT, "Drafts").unwrap().unwrap();
        let raw = "Message-ID: <b@x.test>\r\nTo: Bea <bea@x.test>\r\nBcc: c@x.test\r\n\
                   In-Reply-To: <a@x.test>\r\nReferences: <r@x.test> <a@x.test>\r\n\
                   Subject: Re: Plan\r\n\r\nhola\r\n\r\nadi\u{f3}s\r\n";
        let parsed = mime::parse(ACCOUNT, raw.as_bytes()).unwrap();
        let message = store
            .upsert_message(ACCOUNT, folder.id, &RemoteState::default(), &parsed, true)
            .unwrap();
        let draft = store.remote_draft(message).unwrap().unwrap();
        assert_eq!(draft.message_id.as_deref(), Some("b@x.test"));
        assert!(!draft.foreign);
        assert_eq!(draft.content.mode, DraftMode::Reply);
        assert_eq!(draft.content.text, "hola\n\nadi\u{f3}s");
        assert_eq!(draft.content.to[0].email, "bea@x.test");
        assert_eq!(draft.content.bcc[0].email, "c@x.test");
        assert_eq!(draft.content.in_reply_to.as_deref(), Some("a@x.test"));
        assert_eq!(draft.content.references, ["r@x.test", "a@x.test"]);
    }

    #[test]
    fn changing_account_moves_the_draft_with_its_attachments() {
        let mut store = store();
        store.upsert_account("otra", "otra@x.test", "").unwrap();
        let id = store.save_draft(None, ACCOUNT, &content("uno")).unwrap();
        store.add_draft_attachment(id, &file("a.txt")).unwrap();
        store.release_draft(id).unwrap();
        upload(&mut store, id, "v1@x.test");
        let moved = store.save_draft(Some(id), "otra", &content("uno")).unwrap();
        assert_ne!(moved, id);
        assert_eq!(store.draft(moved).unwrap().unwrap().attachments.len(), 1);
        assert!(store.draft(id).unwrap().unwrap().closed);
        assert_eq!(store.due_drafts(ACCOUNT).unwrap(), [id]);
    }

    #[test]
    fn a_rejected_version_waits_for_the_next_change() {
        let mut store = store();
        let id = store.save_draft(None, ACCOUNT, &content("uno")).unwrap();
        store.release_draft(id).unwrap();
        store.begin_draft_upload(id, "v1@x.test").unwrap().unwrap();
        store.reject_draft_upload(id, "v1@x.test").unwrap();
        assert!(store.due_drafts(ACCOUNT).unwrap().is_empty());
        store.close_all_drafts().unwrap();
        assert_eq!(store.due_drafts(ACCOUNT).unwrap(), [id]);
    }
}
