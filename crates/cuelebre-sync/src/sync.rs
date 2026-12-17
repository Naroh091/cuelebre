// SPDX-License-Identifier: GPL-3.0-only

//! Sincronización de una cuenta IMAP con el almacén local.
//!
//! Esta primera versión es deliberadamente simple: en cada pasada compara la
//! lista completa de UID y marcas de cada carpeta con lo guardado, y descarga
//! enteros los mensajes nuevos. Es correcta pero no óptima; la descarga por
//! ventanas, `CHANGEDSINCE` y QRESYNC llegan con COE-8.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use async_imap::types::Flag;
use cuelebre_core::store::{Folder, RemoteState, StoreError};
use cuelebre_core::{MessageFlags, Store, mime};
use futures::TryStreamExt;

use crate::imap::{ImapConfig, ImapError, ImapSession, KnownState, uid_set};

/// Tiempo máximo en IDLE antes de repasar todas las carpetas. IDLE solo vigila
/// una carpeta, así que el resto se entera de sus cambios en este repaso.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(5 * 60);

const RETRY_MIN: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(60);

/// Mensajes que se piden al servidor en cada orden FETCH de cuerpos.
const BODY_BATCH: usize = 25;

/// Mensajes de los que se piden las marcas en cada orden.
const FLAG_BATCH: usize = 500;

/// Errores de sincronización.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Imap(#[from] ImapError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("la carpeta «{0}» no tiene UIDVALIDITY")]
    MissingUidValidity(String),
    #[error("la carpeta de la tarea ya no existe")]
    TaskFolderMissing,
}

impl From<async_imap::error::Error> for SyncError {
    fn from(err: async_imap::error::Error) -> Self {
        Self::Imap(err.into())
    }
}

type Result<T> = std::result::Result<T, SyncError>;

/// Cuánto correo se trae.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncOptions {
    /// Si se indica, de cada carpeta solo se guardan los mensajes más
    /// recientes, hasta este número. Lo anterior a esa ventana no se descarga,
    /// y lo que quede fuera de ella se retira del almacén local.
    pub max_messages_per_folder: Option<u32>,
    /// No sincroniza las carpetas que solo son otra vista de mensajes que ya
    /// están en otra parte, como «Destacados» e «Importantes» en Gmail.
    pub skip_virtual_folders: bool,
}

impl SyncOptions {
    /// Verdadero si la carpeta debe sincronizarse con estas opciones.
    pub fn includes(&self, folder: &Folder) -> bool {
        use cuelebre_core::FolderRole::{Flagged, Important};
        folder.selectable
            && !(self.skip_virtual_folders && matches!(folder.role, Some(Flagged | Important)))
    }
}

/// Lo que cambió en una carpeta durante una pasada.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderReport {
    pub path: String,
    /// Mensajes nuevos descargados.
    pub added: usize,
    /// Mensajes cuyas marcas cambiaron en el servidor.
    pub flags_updated: usize,
    /// Mensajes que ya no están en el servidor.
    pub removed: usize,
    /// Verdadero si UIDVALIDITY cambió y la carpeta se descargó de nuevo.
    pub reset: bool,
    /// Verdadero si el servidor indicó que nada había cambiado y no se comparó.
    pub unchanged: bool,
}

/// Lo que cambió en una cuenta durante una pasada.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountReport {
    pub folders: Vec<FolderReport>,
    /// Carpetas locales borradas porque ya no existen en el servidor.
    pub folders_removed: usize,
    /// Tareas del usuario enviadas al servidor antes de comparar.
    pub tasks: crate::tasks::TaskRunReport,
}

impl AccountReport {
    /// Total de mensajes nuevos en todas las carpetas.
    pub fn added(&self) -> usize {
        self.folders.iter().map(|folder| folder.added).sum()
    }
}

/// Por dónde va una pasada que está trayendo mensajes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncProgress {
    /// Carpeta que se está descargando; `None` si solo se conoce la lista de carpetas.
    pub folder: Option<String>,
    /// Posición de esa carpeta en la pasada, empezando por 1.
    pub folder_number: usize,
    pub folder_count: usize,
    /// Mensajes nuevos guardados de esa carpeta y los que hay que traer.
    pub folder_done: usize,
    pub folder_total: usize,
    /// Mensajes nuevos guardados en toda la pasada.
    pub added: usize,
}

/// Orden en que se sincronizan las carpetas: primero lo que se mira antes.
fn sync_priority(folder: &Folder) -> u8 {
    use cuelebre_core::FolderRole::{All, Archive, Drafts, Inbox, Junk, Sent, Trash};
    match folder.role {
        Some(Inbox) => 0,
        Some(Sent) => 1,
        Some(Drafts) => 2,
        Some(Archive) => 4,
        Some(All) => 5,
        Some(Trash) => 6,
        Some(Junk) => 7,
        _ => 3,
    }
}

fn flags_of<'a>(flags: impl Iterator<Item = Flag<'a>>) -> MessageFlags {
    let mut out = MessageFlags::default();
    for flag in flags {
        match flag {
            Flag::Seen => out.seen = true,
            Flag::Flagged => out.flagged = true,
            Flag::Answered => out.answered = true,
            Flag::Draft => out.draft = true,
            Flag::Deleted => out.deleted = true,
            _ => {}
        }
    }
    out
}

/// Iguala la lista local de carpetas con la del servidor.
pub async fn sync_folder_list(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
) -> Result<usize> {
    let remote = session.list_folders().await?;
    let remote_paths: HashSet<&str> = remote.iter().map(|folder| folder.path.as_str()).collect();
    let mut removed = 0;
    for local in store.folders(account_id)? {
        if !remote_paths.contains(local.path.as_str()) {
            store.delete_folder(local.id)?;
            removed += 1;
        }
    }
    for folder in &remote {
        store.upsert_folder(
            account_id,
            &folder.path,
            folder.delimiter.as_deref(),
            folder.role,
            folder.selectable,
        )?;
    }
    Ok(removed)
}

/// Iguala el contenido local de una carpeta con el del servidor.
pub async fn sync_folder(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
    folder: &Folder,
    options: SyncOptions,
) -> Result<FolderReport> {
    sync_folder_reporting(session, store, account_id, folder, options, &mut |_, _| {}).await
}

/// Como [`sync_folder`], avisando tras guardar cada lote con los mensajes
/// guardados y el total por traer.
async fn sync_folder_reporting(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
    folder: &Folder,
    options: SyncOptions,
    on_batch: &mut impl FnMut(usize, usize),
) -> Result<FolderReport> {
    let mut report = FolderReport {
        path: folder.path.clone(),
        ..FolderReport::default()
    };
    let condstore = session.has_capability("CONDSTORE");
    let mailbox = if condstore {
        session.session.select_condstore(&folder.path).await?
    } else {
        session.session.select(&folder.path).await?
    };
    let uid_validity = mailbox
        .uid_validity
        .ok_or_else(|| SyncError::MissingUidValidity(folder.path.clone()))?;

    // Atajo de CONDSTORE: mismo HIGHESTMODSEQ, mismo UIDNEXT y mismo número de
    // mensajes significa que no hay nada nuevo, cambiado ni borrado.
    let local_count = store.message_count(folder.id)?;
    let wanted = options
        .max_messages_per_folder
        .map_or(mailbox.exists, |limit| limit.min(mailbox.exists));
    if folder.uid_validity == Some(uid_validity)
        && mailbox.highest_modseq.is_some()
        && folder.highest_modseq == mailbox.highest_modseq
        && folder.uid_next == mailbox.uid_next
        && local_count >= u64::from(wanted)
    {
        report.unchanged = true;
        return Ok(report);
    }

    report.reset = store.set_folder_sync_state(
        folder.id,
        uid_validity,
        folder
            .uid_next
            .filter(|_| folder.uid_validity == Some(uid_validity)),
        folder
            .highest_modseq
            .filter(|_| folder.uid_validity == Some(uid_validity)),
    )?;

    // Estado remoto completo: UID y marcas de todos los mensajes.
    let mut remote: HashMap<u32, (MessageFlags, Option<u64>)> = HashMap::new();
    let items = if condstore {
        "(UID FLAGS MODSEQ)"
    } else {
        "(UID FLAGS)"
    };
    if wanted > 0 {
        // Con límite se piden solo los últimos por número de secuencia.
        let first = mailbox.exists - wanted + 1;
        let mut stream = session.session.fetch(format!("{first}:*"), items).await?;
        while let Some(fetch) = stream.try_next().await? {
            if let Some(uid) = fetch.uid {
                remote.insert(uid, (flags_of(fetch.flags()), fetch.modseq));
            }
        }
    }

    // Lo que trajo una búsqueda puede quedar fuera de esa ventana: se
    // comprueba aparte para no darlo por borrado.
    let local_uids = store.uids(folder.id)?;
    if wanted < mailbox.exists {
        let mut outside = store.kept_uids(folder.id)?;
        outside.retain(|uid| !remote.contains_key(uid));
        for batch in outside.chunks(FLAG_BATCH) {
            let mut stream = session.session.uid_fetch(uid_set(batch), items).await?;
            while let Some(fetch) = stream.try_next().await? {
                if let Some(uid) = fetch.uid {
                    remote.insert(uid, (flags_of(fetch.flags()), fetch.modseq));
                }
            }
        }
    }

    // Lo que el usuario ha cambiado y el servidor aún no sabe se respeta.
    let protected = store.protected_uids(folder.id)?;

    // Borrados: lo que está guardado y ya no existe en el servidor.
    let gone: Vec<u32> = local_uids
        .iter()
        .copied()
        .filter(|uid| !remote.contains_key(uid))
        .collect();
    report.removed = store.delete_messages(folder.id, &gone)?;

    // Marcas: se comparan con lo guardado para no reescribir lo que no cambió.
    let local_flags: HashMap<u32, MessageFlags> = store
        .messages(folder.id, u32::MAX, 0)?
        .into_iter()
        .map(|message| (message.uid, message.flags))
        .collect();
    for (uid, (flags, modseq)) in &remote {
        if protected.marks.contains(uid) {
            continue;
        }
        if local_flags.get(uid).is_some_and(|local| local != flags) {
            store.set_flags(folder.id, *uid, *flags, *modseq)?;
            report.flags_updated += 1;
        }
    }

    // Nuevos: se descargan enteros, por lotes, del más reciente al más antiguo
    // para que lo último que ha llegado aparezca primero.
    let mut new_uids: Vec<u32> = remote
        .keys()
        .copied()
        .filter(|uid| !local_flags.contains_key(uid) && !protected.removed.contains(uid))
        .collect();
    new_uids.sort_unstable();
    for batch in new_uids.rchunks(BODY_BATCH) {
        let modseqs = |uid: u32| remote.get(&uid).and_then(|(_, modseq)| *modseq);
        report.added += download(session, store, account_id, folder.id, batch, modseqs).await?;
        on_batch(report.added, new_uids.len());
    }

    store.set_folder_sync_state(
        folder.id,
        uid_validity,
        mailbox.uid_next,
        mailbox.highest_modseq,
    )?;
    Ok(report)
}

/// Descarga enteros unos mensajes de la carpeta seleccionada y los guarda.
/// Devuelve cuántos.
pub(crate) async fn download(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
    folder_id: i64,
    uids: &[u32],
    modseq: impl Fn(u32) -> Option<u64>,
) -> Result<usize> {
    let mut stream = session
        .session
        .uid_fetch(
            uid_set(uids),
            "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[])",
        )
        .await?;
    let mut fetched = Vec::with_capacity(uids.len());
    while let Some(fetch) = stream.try_next().await? {
        fetched.push(fetch);
    }
    drop(stream);
    let mut added = 0;
    for fetch in fetched {
        let (Some(uid), Some(raw)) = (fetch.uid, fetch.body()) else {
            continue;
        };
        let Some(parsed) = mime::parse(account_id, raw) else {
            continue;
        };
        let state = RemoteState {
            uid,
            flags: flags_of(fetch.flags()),
            size: u64::from(fetch.size.unwrap_or(raw.len() as u32)),
            internal_date: fetch.internal_date().map(|date| date.timestamp()),
            modseq: modseq(uid),
        };
        store.upsert_message(account_id, folder_id, &state, &parsed, true)?;
        added += 1;
    }
    Ok(added)
}

/// Sincroniza todas las carpetas seleccionables de una cuenta sobre una sesión abierta.
pub async fn sync_session(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
) -> Result<AccountReport> {
    sync_session_with(session, store, account_id, SyncOptions::default()).await
}

/// Como [`sync_session`], eligiendo cuánto correo se trae.
pub async fn sync_session_with(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
    options: SyncOptions,
) -> Result<AccountReport> {
    sync_session_reporting(session, store, account_id, options, &mut |_| {}).await
}

/// Como [`sync_session_with`], avisando de lo que se va guardando: al conocer
/// la lista de carpetas si hay alguna nueva y después de cada lote de mensajes.
pub async fn sync_session_reporting(
    session: &mut ImapSession,
    store: &mut Store,
    account_id: &str,
    options: SyncOptions,
    on_progress: &mut impl FnMut(SyncProgress),
) -> Result<AccountReport> {
    // Primero lo pendiente del usuario, para comparar después con un servidor al día.
    let tasks = crate::tasks::run_due_tasks(session, store, account_id).await?;
    crate::drafts::run_due_drafts(session, store, account_id).await?;
    let folders_before = store.folders(account_id)?.len();
    let folders_removed = sync_folder_list(session, store, account_id).await?;
    let mut report = AccountReport {
        folders_removed,
        tasks,
        ..AccountReport::default()
    };
    let mut folders = store.folders(account_id)?;
    let has_new_folders = folders.len() + folders_removed > folders_before;
    folders.retain(|folder| options.includes(folder));
    folders.sort_by_key(sync_priority);
    let folder_count = folders.len();
    if has_new_folders {
        on_progress(SyncProgress {
            folder: None,
            folder_number: 0,
            folder_count,
            folder_done: 0,
            folder_total: 0,
            added: 0,
        });
    }
    for (index, folder) in folders.iter().enumerate() {
        // Una primera pasada puede durar minutos: lo que el usuario haga
        // mientras tanto se envía entre carpeta y carpeta.
        if index > 0 {
            let tasks = crate::tasks::run_due_tasks(session, store, account_id).await?;
            crate::drafts::run_due_drafts(session, store, account_id).await?;
            report.tasks.done += tasks.done;
            report.tasks.failed += tasks.failed;
        }
        let added_before = report.added();
        let mut on_batch = |done, total| {
            on_progress(SyncProgress {
                folder: Some(folder.path.clone()),
                folder_number: index + 1,
                folder_count,
                folder_done: done,
                folder_total: total,
                added: added_before + done,
            });
        };
        let folder_report =
            sync_folder_reporting(session, store, account_id, folder, options, &mut on_batch)
                .await?;
        report.folders.push(folder_report);
    }
    // Los borradores que ya han vuelto con su carpeta no hacen falta dos veces.
    store.remove_finished_drafts()?;
    Ok(report)
}

/// Conecta, sincroniza la cuenta entera una vez y cierra la sesión.
pub async fn sync_account(
    config: &ImapConfig,
    store: &mut Store,
    account_id: &str,
) -> Result<AccountReport> {
    sync_account_with(config, store, account_id, SyncOptions::default()).await
}

/// Como [`sync_account`], eligiendo cuánto correo se trae.
pub async fn sync_account_with(
    config: &ImapConfig,
    store: &mut Store,
    account_id: &str,
    options: SyncOptions,
) -> Result<AccountReport> {
    let mut session = ImapSession::connect(config).await?;
    let report = sync_session_with(&mut session, store, account_id, options).await?;
    session.logout().await?;
    Ok(report)
}

/// Lo que va ocurriendo mientras se vigila una cuenta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    /// Una pasada en curso ha guardado algo que ya se puede mostrar.
    Progress(SyncProgress),
    /// Terminó una pasada de sincronización.
    Synced(AccountReport),
    /// Se perdió la conexión; se reintentará tras la espera indicada.
    Disconnected { error: String, retry_in: Duration },
}

/// Carpeta que se vigila con IDLE: «Todos» si existe (Gmail), si no el INBOX.
fn watched_folder(store: &Store, account_id: &str) -> Result<String> {
    let folders = store.folders(account_id)?;
    let by_role = |role| folders.iter().find(|folder| folder.role == Some(role));
    Ok(by_role(cuelebre_core::FolderRole::All)
        .or_else(|| by_role(cuelebre_core::FolderRole::Inbox))
        .map_or_else(|| "INBOX".to_owned(), |folder| folder.path.clone()))
}

/// Mantiene una cuenta al día de forma indefinida.
///
/// Sincroniza, espera con IDLE a que llegue algo y vuelve a sincronizar. Si la
/// conexión se cae, reintenta con esperas crecientes. Solo termina con un
/// error que reintentar no arregla: credenciales rechazadas o un fallo del
/// almacén. Para detenerla basta con cancelar el futuro.
pub async fn watch_account(
    config: &ImapConfig,
    store: &mut Store,
    account_id: &str,
    poll_interval: Duration,
    on_event: impl FnMut(WatchEvent),
) -> Result<std::convert::Infallible> {
    watch_account_with(
        config,
        store,
        account_id,
        poll_interval,
        SyncOptions::default(),
        on_event,
    )
    .await
}

/// Como [`watch_account`], eligiendo cuánto correo se trae.
pub async fn watch_account_with(
    config: &ImapConfig,
    store: &mut Store,
    account_id: &str,
    poll_interval: Duration,
    options: SyncOptions,
    on_event: impl FnMut(WatchEvent),
) -> Result<std::convert::Infallible> {
    let never = tokio::sync::Notify::new();
    watch_account_woken(
        config,
        store,
        account_id,
        poll_interval,
        options,
        &never,
        on_event,
    )
    .await
}

/// Como [`watch_account_with`], con un aviso para no esperar.
///
/// Al notificar `wake`, la cuenta deja la espera y hace otra pasada enseguida.
/// Sirve para enviar al servidor una tarea recién encolada desde otra conexión
/// a la base de datos. Un aviso que llega durante una pasada no se pierde.
pub async fn watch_account_woken(
    config: &ImapConfig,
    store: &mut Store,
    account_id: &str,
    poll_interval: Duration,
    options: SyncOptions,
    wake: &tokio::sync::Notify,
    mut on_event: impl FnMut(WatchEvent),
) -> Result<std::convert::Infallible> {
    let mut retry_in = RETRY_MIN;
    loop {
        let error = match watch_connection(
            config,
            store,
            account_id,
            &Pace {
                poll_interval,
                options,
                wake,
            },
            &mut on_event,
            &mut retry_in,
        )
        .await
        {
            Err(SyncError::Imap(ImapError::Auth(reason))) => {
                return Err(ImapError::Auth(reason).into());
            }
            Err(SyncError::Imap(error)) => error.to_string(),
            Err(other) => return Err(other),
            Ok(never) => match never {},
        };
        on_event(WatchEvent::Disconnected { error, retry_in });
        tokio::time::sleep(retry_in).await;
        retry_in = (retry_in * 2).min(RETRY_MAX);
    }
}

/// Cada cuánto y cuánto se sincroniza mientras se vigila.
struct Pace<'a> {
    poll_interval: Duration,
    options: SyncOptions,
    wake: &'a tokio::sync::Notify,
}

/// Vigila la cuenta sobre una única conexión, hasta que esta falle.
async fn watch_connection(
    config: &ImapConfig,
    store: &mut Store,
    account_id: &str,
    pace: &Pace<'_>,
    on_event: &mut impl FnMut(WatchEvent),
    retry_in: &mut Duration,
) -> Result<std::convert::Infallible> {
    let mut session = ImapSession::connect(config).await?;
    loop {
        let report = sync_session_reporting(
            &mut session,
            store,
            account_id,
            pace.options,
            &mut |progress| on_event(WatchEvent::Progress(progress)),
        )
        .await?;
        // Una pasada completa demuestra que la conexión funciona.
        *retry_in = RETRY_MIN;
        on_event(WatchEvent::Synced(report));
        let folder = watched_folder(store, account_id)?;
        session = if session.has_capability("IDLE") {
            let known = store
                .folder_by_path(account_id, &folder)?
                .map(|folder| KnownState {
                    uid_next: folder.uid_next,
                    highest_modseq: folder.highest_modseq,
                });
            session
                .idle_until(&folder, pace.poll_interval, pace.wake.notified(), known)
                .await?
                .0
        } else {
            tokio::select! {
                () = tokio::time::sleep(pace.poll_interval) => {}
                () = pace.wake.notified() => {}
            }
            session
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_flags_are_mapped_and_others_ignored() {
        let flags = flags_of([Flag::Seen, Flag::Recent, Flag::Custom("$Junk".into())].into_iter());
        assert_eq!(
            flags,
            MessageFlags {
                seen: true,
                ..MessageFlags::default()
            }
        );
    }

    #[test]
    fn virtual_folders_are_skipped_only_when_asked() {
        use cuelebre_core::FolderRole;
        let folder = |role, selectable| Folder {
            id: 1,
            account_id: "c".into(),
            path: "x".into(),
            delimiter: None,
            role,
            selectable,
            uid_validity: None,
            uid_next: None,
            highest_modseq: None,
        };
        let all = SyncOptions::default();
        let gmail = SyncOptions {
            skip_virtual_folders: true,
            ..SyncOptions::default()
        };
        assert!(all.includes(&folder(Some(FolderRole::Flagged), true)));
        assert!(!gmail.includes(&folder(Some(FolderRole::Flagged), true)));
        assert!(!gmail.includes(&folder(Some(FolderRole::Important), true)));
        assert!(gmail.includes(&folder(Some(FolderRole::All), true)));
        assert!(gmail.includes(&folder(None, true)));
        assert!(!all.includes(&folder(None, false)));
    }
}
