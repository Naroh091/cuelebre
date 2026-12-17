// SPDX-License-Identifier: GPL-3.0-only

//! Pruebas de conexión y sincronización contra el servidor de correo local.
//!
//! Cada prueba usa una cuenta propia, así que pueden ejecutarse en paralelo y
//! repetirse sin reiniciar el servidor.

use cuelebre_core::{FolderRole, Mark, Store, TaskKind, TaskState};
use cuelebre_sync::imap::{Auth, ImapConfig, ImapError, ImapSession, Security};
use cuelebre_sync::search::search_server;
use cuelebre_sync::sync::{
    SyncOptions, WatchEvent, sync_account, sync_folder, sync_session, sync_session_with,
    watch_account, watch_account_woken,
};
use cuelebre_sync::tasks::run_due_tasks;
use cuelebre_testkit::{Imap, PASSWORD};

fn unique_user(test: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!("{test}-{}-{nanos}@cuelebre.test", std::process::id())
}

fn config(user: &str, security: Security) -> ImapConfig {
    ImapConfig {
        host: "127.0.0.1".into(),
        port: if security == Security::Tls {
            31993
        } else {
            31143
        },
        security,
        auth: Auth::Password {
            user: user.into(),
            password: PASSWORD.into(),
        },
        accept_invalid_certs: true,
    }
}

/// Carga los correos de ejemplo en el INBOX de una cuenta nueva.
fn seed(user: &str) -> usize {
    let mut imap = Imap::login(user).unwrap();
    let paths = cuelebre_testkit::fixture_paths().unwrap();
    for path in &paths {
        let raw = cuelebre_testkit::to_crlf(&std::fs::read(path).unwrap());
        imap.append("INBOX", "", None, &raw).unwrap();
    }
    paths.len()
}

fn store_for(account: &str) -> Store {
    let store = Store::open_in_memory().unwrap();
    store.upsert_account(account, account, "").unwrap();
    store
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn connects_with_every_security_mode() {
    let user = unique_user("conexion");
    for security in [Security::None, Security::StartTls, Security::Tls] {
        let session = ImapSession::connect(&config(&user, security))
            .await
            .unwrap();
        assert!(session.has_capability("IDLE"), "{security:?}");
        assert!(session.has_capability("condstore"), "{security:?}");
        session.logout().await.unwrap();
    }
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn self_signed_certificate_is_rejected_by_default() {
    let user = unique_user("certificado");
    for security in [Security::Tls, Security::StartTls] {
        let mut strict = config(&user, security);
        strict.accept_invalid_certs = false;
        let result = ImapSession::connect(&strict).await;
        assert!(matches!(result, Err(ImapError::Tls(_))), "{security:?}");
    }
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn wrong_password_is_an_auth_error() {
    let mut wrong = config(&unique_user("clave"), Security::None);
    wrong.auth = Auth::Password {
        user: "ana@cuelebre.test".into(),
        password: "mala".into(),
    };
    assert!(matches!(
        ImapSession::connect(&wrong).await,
        Err(ImapError::Auth(_))
    ));
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn folders_are_listed_with_their_roles() {
    let user = unique_user("carpetas");
    Imap::login(&user)
        .unwrap()
        .command("CREATE \"Proyectos/Cuelebre\"")
        .unwrap();
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    let folders = session.list_folders().await.unwrap();
    let role = |path: &str| folders.iter().find(|f| f.path == path).unwrap().role;
    assert_eq!(role("INBOX"), Some(FolderRole::Inbox));
    assert_eq!(role("Sent"), Some(FolderRole::Sent));
    assert_eq!(role("Drafts"), Some(FolderRole::Drafts));
    assert_eq!(role("Trash"), Some(FolderRole::Trash));
    assert_eq!(role("Junk"), Some(FolderRole::Junk));
    assert_eq!(role("Archive"), Some(FolderRole::Archive));
    assert_eq!(role("Proyectos/Cuelebre"), None);
    assert!(folders.iter().all(|f| f.delimiter.as_deref() == Some("/")));
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn first_sync_downloads_everything_and_second_finds_nothing() {
    let user = unique_user("inicial");
    let seeded = seed(&user);
    let mut store = store_for(&user);

    let report = sync_account(&config(&user, Security::Tls), &mut store, &user)
        .await
        .unwrap();
    assert_eq!(report.added(), seeded);
    let inbox = store.folder_by_path(&user, "INBOX").unwrap().unwrap();
    assert_eq!(store.message_count(inbox.id).unwrap(), seeded as u64);
    assert!(inbox.uid_validity.is_some() && inbox.highest_modseq.is_some());
    assert_eq!(store.folders(&user).unwrap().len(), 6);

    // Lo descargado se puede leer y buscar.
    let found = store.search(&user, "presentacion otoño", 10).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].subject, "Presentación de otoño — versión final");
    let (text, html) = store.body(found[0].id).unwrap().unwrap();
    assert!(text.unwrap().contains("¿Puedes revisarla mañana?"));
    assert!(html.is_some());
    assert_eq!(store.search(&user, "cumpleaños", 10).unwrap().len(), 1);

    let again = sync_account(&config(&user, Security::Tls), &mut store, &user)
        .await
        .unwrap();
    assert_eq!(again.added(), 0);
    assert!(
        again.folders.iter().all(|folder| folder.unchanged),
        "{again:?}"
    );
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn later_sync_applies_new_changed_and_deleted_messages() {
    let user = unique_user("cambios");
    Imap::login(&user).unwrap().command("CREATE Vieja").unwrap();
    let seeded = seed(&user);
    let mut store = store_for(&user);
    let mut session = ImapSession::connect(&config(&user, Security::None))
        .await
        .unwrap();
    sync_session(&mut session, &mut store, &user).await.unwrap();

    // Otro cliente marca un mensaje, borra otro y recibe uno nuevo.
    let mut other = Imap::login(&user).unwrap();
    other.command("SELECT INBOX").unwrap();
    other
        .command("UID STORE 2 +FLAGS (\\Seen \\Flagged)")
        .unwrap();
    other.command("UID STORE 5 +FLAGS (\\Deleted)").unwrap();
    other.command("EXPUNGE").unwrap();
    other
        .append(
            "INBOX",
            "\\Seen",
            None,
            b"Subject: recien llegado\r\nMessage-ID: <nuevo@x>\r\n\r\nhola\r\n",
        )
        .unwrap();
    other.command("CREATE Nueva").unwrap();
    other.command("DELETE Vieja").unwrap();

    let report = sync_session(&mut session, &mut store, &user).await.unwrap();
    session.logout().await.unwrap();
    let inbox_report = report
        .folders
        .iter()
        .find(|folder| folder.path == "INBOX")
        .unwrap();
    assert_eq!(
        (
            inbox_report.added,
            inbox_report.flags_updated,
            inbox_report.removed,
            inbox_report.reset
        ),
        (1, 1, 1, false)
    );
    assert_eq!(report.folders_removed, 1);
    assert!(store.folder_by_path(&user, "Nueva").unwrap().is_some());
    assert!(store.folder_by_path(&user, "Vieja").unwrap().is_none());

    let inbox = store.folder_by_path(&user, "INBOX").unwrap().unwrap();
    let messages = store.messages(inbox.id, 100, 0).unwrap();
    assert_eq!(messages.len(), seeded);
    assert!(messages.iter().all(|message| message.uid != 5));
    let changed = messages.iter().find(|message| message.uid == 2).unwrap();
    assert!(changed.flags.seen && changed.flags.flagged);
    let new = messages
        .iter()
        .find(|message| message.subject == "recien llegado")
        .unwrap();
    assert!(new.flags.seen && new.has_body);
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn watching_picks_up_new_mail_without_polling() {
    use std::time::Duration;

    let user = unique_user("vigilar");
    let seeded = seed(&user);
    let (events_tx, mut events) = tokio::sync::mpsc::unbounded_channel();
    let watcher = tokio::spawn({
        let user = user.clone();
        async move {
            let mut store = store_for(&user);
            // El repaso periódico queda muy lejos: solo IDLE puede despertar la cuenta.
            let poll = Duration::from_secs(600);
            let config = config(&user, Security::Tls);
            watch_account(&config, &mut store, &user, poll, |event| {
                let _ = events_tx.send(event);
            })
            .await
        }
    });
    let mut next_sync = async || {
        loop {
            let event = tokio::time::timeout(Duration::from_secs(20), events.recv()).await;
            match event.expect("la cuenta no reaccionó a tiempo").unwrap() {
                WatchEvent::Progress(_) => {}
                WatchEvent::Synced(report) => break report,
                WatchEvent::Disconnected { error, .. } => panic!("conexión perdida: {error}"),
            }
        }
    };

    assert_eq!(next_sync().await.added(), seeded);

    // Dos entregas: una nada más terminar la pasada, cuando la cuenta puede
    // no haber entrado aún en IDLE, y otra con la espera ya en marcha.
    for (number, pause) in [(1, 0), (2, 700)] {
        tokio::time::sleep(Duration::from_millis(pause)).await;
        let started = std::time::Instant::now();
        let message =
            format!("Subject: aviso {number}\r\nMessage-ID: <aviso{number}@x>\r\n\r\nhola\r\n");
        Imap::login(&user)
            .unwrap()
            .append("INBOX", "", None, message.as_bytes())
            .unwrap();
        assert_eq!(next_sync().await.added(), 1, "entrega {number}");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "tardó {:?}",
            started.elapsed()
        );
    }

    watcher.abort();
}

fn smtp_config(user: &str, security: Security) -> cuelebre_sync::smtp::SmtpConfig {
    cuelebre_sync::smtp::SmtpConfig {
        host: "127.0.0.1".into(),
        port: if security == Security::Tls {
            31465
        } else {
            31587
        },
        security,
        auth: Auth::Password {
            user: user.into(),
            password: PASSWORD.into(),
        },
        accept_invalid_certs: true,
    }
}

fn address(email: &str) -> cuelebre_core::Address {
    cuelebre_core::Address {
        name: None,
        email: email.into(),
    }
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn mail_is_sent_with_every_security_mode() {
    use cuelebre_sync::smtp::{OutgoingMessage, SmtpError, send};

    let user = unique_user("envio");
    for security in [Security::None, Security::StartTls, Security::Tls] {
        let subject = format!("envio-{security:?}-{}", user.replace('@', "-"));
        let message = OutgoingMessage {
            from: Some(address(&user)),
            to: vec![address("externo@example.test")],
            bcc: vec![address("oculto@example.test")],
            subject: subject.clone(),
            text: "Cuerpo con eñe.\n.línea con punto".into(),
            ..OutgoingMessage::default()
        };
        let sent = send(&smtp_config(&user, security), &message).await.unwrap();
        assert!(String::from_utf8_lossy(&sent.raw).contains("oculto@example.test"));

        let found = cuelebre_testkit::mailpit_search(&format!("subject:{subject}")).unwrap();
        assert!(
            found.contains("\"messages_count\":1"),
            "{security:?}: {found}"
        );
        // El destinatario oculto recibe el mensaje sin figurar en las cabeceras.
        assert!(
            found.contains("oculto@example.test"),
            "{security:?}: {found}"
        );
        assert!(found.contains(".línea con punto"), "{security:?}: {found}");
    }

    let mut strict = smtp_config(&user, Security::Tls);
    strict.accept_invalid_certs = false;
    let message = OutgoingMessage {
        from: Some(address(&user)),
        to: vec![address("externo@example.test")],
        ..OutgoingMessage::default()
    };
    assert!(matches!(
        send(&strict, &message).await,
        Err(SmtpError::Transport(_))
    ));
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn a_sent_reply_lands_in_sent_and_joins_its_thread() {
    use cuelebre_sync::smtp::{OutgoingMessage, send};

    let user = unique_user("respuesta");
    seed(&user);
    let mut store = store_for(&user);
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    sync_session(&mut session, &mut store, &user).await.unwrap();

    // Se responde al último mensaje del hilo «Fecha de lanzamiento».
    let reply = OutgoingMessage {
        from: Some(address(&user)),
        to: vec![address("carlos@cuelebre.test")],
        subject: "Re: Fecha de lanzamiento".into(),
        text: "De acuerdo, el 22.".into(),
        in_reply_to: Some("hilo-c@cuelebre.test".into()),
        references: vec![
            "hilo-a@cuelebre.test".into(),
            "hilo-b@cuelebre.test".into(),
            "hilo-c@cuelebre.test".into(),
        ],
        ..OutgoingMessage::default()
    };
    let sent = send(&smtp_config(&user, Security::StartTls), &reply)
        .await
        .unwrap();
    session
        .append("Sent", &sent.raw, &["\\Seen"])
        .await
        .unwrap();
    let report = sync_session(&mut session, &mut store, &user).await.unwrap();
    session.logout().await.unwrap();
    assert_eq!(report.added(), 1);

    let sent_folder = store.folder_by_path(&user, "Sent").unwrap().unwrap();
    let threads = store.threads(&user, Some(sent_folder.id), 10, 0).unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].subject, "Fecha de lanzamiento");
    assert_eq!(threads[0].message_count, 4);
    assert_eq!(threads[0].snippet, "De acuerdo, el 22.");
    let last = store.thread_messages(threads[0].id).unwrap().pop().unwrap();
    assert!(last.flags.seen);
    assert_eq!(last.folder_id, sent_folder.id);
}

/// Marcas de un mensaje según el servidor, vistas desde otra conexión.
fn server_flags(user: &str, folder: &str, uid: u32) -> String {
    let mut imap = Imap::login(user).unwrap();
    imap.command(&format!("EXAMINE \"{folder}\"")).unwrap();
    imap.command(&format!("UID FETCH {uid} (FLAGS)"))
        .unwrap()
        .join("\n")
}

fn mark(folder_id: i64, uids: &[u32], mark: Mark, value: bool) -> TaskKind {
    TaskKind::SetMark {
        folder_id,
        uids: uids.to_vec(),
        mark,
        value,
    }
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn marks_are_applied_locally_at_once_and_on_the_server_when_tasks_run() {
    let user = unique_user("marcas");
    seed(&user);
    let mut store = store_for(&user);
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    sync_session(&mut session, &mut store, &user).await.unwrap();
    let inbox = store.folder_by_path(&user, "INBOX").unwrap().unwrap();

    for kind in [
        mark(inbox.id, &[1, 2, 3], Mark::Seen, true),
        mark(inbox.id, &[2], Mark::Flagged, true),
        mark(inbox.id, &[3], Mark::Seen, false),
    ] {
        store.enqueue_task(&user, &kind).unwrap();
    }

    // Efecto local inmediato; el servidor todavía no sabe nada.
    let local = |store: &Store, uid| store.flags(inbox.id, uid).unwrap().unwrap();
    assert!(local(&store, 1).seen && !local(&store, 1).flagged);
    assert!(local(&store, 2).seen && local(&store, 2).flagged);
    assert!(!local(&store, 3).seen);
    assert!(!server_flags(&user, "INBOX", 2).contains("\\Flagged"));

    let report = run_due_tasks(&mut session, &mut store, &user)
        .await
        .unwrap();
    assert_eq!((report.done, report.failed), (3, 0));
    assert!(server_flags(&user, "INBOX", 1).contains("\\Seen"));
    assert!(server_flags(&user, "INBOX", 2).contains("\\Flagged"));
    assert!(!server_flags(&user, "INBOX", 3).contains("\\Seen"));
    assert!(store.due_tasks(&user, i64::MAX).unwrap().is_empty());

    // Una sincronización posterior no encuentra nada que corregir.
    let report = sync_session(&mut session, &mut store, &user).await.unwrap();
    let inbox_report = report
        .folders
        .iter()
        .find(|folder| folder.path == "INBOX")
        .unwrap();
    assert_eq!(
        (
            inbox_report.added,
            inbox_report.flags_updated,
            inbox_report.removed
        ),
        (0, 0, 0)
    );
    session.logout().await.unwrap();
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn a_task_the_server_rejects_is_undone_and_does_not_block_the_queue() {
    let user = unique_user("deshacer");
    seed(&user);
    let mut imap = Imap::login(&user).unwrap();
    imap.command("CREATE \"Temporal\"").unwrap();
    let raw = cuelebre_testkit::to_crlf(
        &std::fs::read(&cuelebre_testkit::fixture_paths().unwrap()[0]).unwrap(),
    );
    imap.append("Temporal", "", None, &raw).unwrap();

    let mut store = store_for(&user);
    let mut session = ImapSession::connect(&config(&user, Security::None))
        .await
        .unwrap();
    sync_session(&mut session, &mut store, &user).await.unwrap();
    let temporal = store.folder_by_path(&user, "Temporal").unwrap().unwrap();
    let inbox = store.folder_by_path(&user, "INBOX").unwrap().unwrap();

    // La carpeta desaparece del servidor sin que el almacén local lo sepa.
    imap.command("DELETE \"Temporal\"").unwrap();
    let doomed = store
        .enqueue_task(&user, &mark(temporal.id, &[1], Mark::Seen, true))
        .unwrap();
    let fine = store
        .enqueue_task(&user, &mark(inbox.id, &[1], Mark::Flagged, true))
        .unwrap();
    assert!(store.flags(temporal.id, 1).unwrap().unwrap().seen);

    let report = run_due_tasks(&mut session, &mut store, &user)
        .await
        .unwrap();
    session.logout().await.unwrap();
    assert_eq!((report.done, report.failed), (1, 1));
    assert!(!store.flags(temporal.id, 1).unwrap().unwrap().seen);
    let doomed = store.task(doomed.id).unwrap().unwrap();
    assert_eq!(doomed.state, TaskState::Failed);
    assert!(doomed.last_error.is_some());
    assert_eq!(store.task(fine.id).unwrap().unwrap().state, TaskState::Done);
    assert!(server_flags(&user, "INBOX", 1).contains("\\Flagged"));
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn syncing_respects_changes_the_server_has_not_received_yet() {
    let user = unique_user("pendiente");
    let seeded = seed(&user) as u64;
    let mut store = store_for(&user);
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    sync_session(&mut session, &mut store, &user).await.unwrap();
    let inbox = store.folder_by_path(&user, "INBOX").unwrap().unwrap();

    store
        .enqueue_task(&user, &mark(inbox.id, &[2], Mark::Flagged, true))
        .unwrap();
    store.enqueue_trash(&user, inbox.id, &[4, 5]).unwrap();

    // Se sincroniza la carpeta sin haber enviado las tareas, como ocurriría
    // si la conexión hubiera fallado justo antes.
    let inbox = store.folder_by_path(&user, "INBOX").unwrap().unwrap();
    let report = sync_folder(
        &mut session,
        &mut store,
        &user,
        &inbox,
        SyncOptions::default(),
    )
    .await
    .unwrap();
    assert_eq!((report.added, report.flags_updated), (0, 0));
    assert!(store.flags(inbox.id, 2).unwrap().unwrap().flagged);
    assert_eq!(store.message_count(inbox.id).unwrap(), seeded - 2);

    // Al sincronizar la cuenta entera se envían y todo cuadra con el servidor.
    let report = sync_session(&mut session, &mut store, &user).await.unwrap();
    session.logout().await.unwrap();
    assert_eq!((report.tasks.done, report.tasks.failed), (2, 0));
    let trash = store.folder_by_path(&user, "Trash").unwrap().unwrap();
    assert_eq!(store.message_count(trash.id).unwrap(), 2);
    assert_eq!(store.message_count(inbox.id).unwrap(), seeded - 2);
    assert!(server_flags(&user, "INBOX", 2).contains("\\Flagged"));
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn moving_and_trashing_messages() {
    let user = unique_user("mover");
    let seeded = seed(&user) as u64;
    let mut store = store_for(&user);
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    sync_session(&mut session, &mut store, &user).await.unwrap();
    let folder = |store: &Store, path: &str| store.folder_by_path(&user, path).unwrap().unwrap();
    let count = |store: &Store, path: &str| store.message_count(folder(store, path).id).unwrap();

    // Mover: sale del origen al instante y llega al destino al sincronizar.
    let (inbox, archive) = (folder(&store, "INBOX"), folder(&store, "Archive"));
    store
        .enqueue_task(
            &user,
            &TaskKind::Move {
                folder_id: inbox.id,
                uids: vec![4, 5, 6],
                destination_id: archive.id,
            },
        )
        .unwrap();
    assert_eq!(count(&store, "INBOX"), seeded - 3);
    sync_session(&mut session, &mut store, &user).await.unwrap();
    assert_eq!(
        (count(&store, "INBOX"), count(&store, "Archive")),
        (seeded - 3, 3)
    );
    // El hilo sigue entero en su carpeta nueva.
    let threads = store.threads(&user, Some(archive.id), 10, 0).unwrap();
    assert_eq!((threads.len(), threads[0].message_count), (1, 3));

    // Papelera: primero se mueve, y desde la papelera se borra del todo.
    let task = store.enqueue_trash(&user, inbox.id, &[1]).unwrap();
    assert!(matches!(task.kind, TaskKind::Move { .. }));
    sync_session(&mut session, &mut store, &user).await.unwrap();
    assert_eq!(
        (count(&store, "INBOX"), count(&store, "Trash")),
        (seeded - 4, 1)
    );

    let trash_folder = folder(&store, "Trash");
    let uid = store.uids(trash_folder.id).unwrap()[0];
    let task = store.enqueue_trash(&user, trash_folder.id, &[uid]).unwrap();
    assert!(matches!(task.kind, TaskKind::Delete { .. }));
    let report = sync_session(&mut session, &mut store, &user).await.unwrap();
    session.logout().await.unwrap();
    assert_eq!(count(&store, "Trash"), 0);
    assert_eq!(report.added(), 0);
    assert_eq!(
        Imap::login(&user).unwrap().message_count("Trash").unwrap(),
        0
    );
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn an_undone_task_never_reaches_the_server() {
    let user = unique_user("deshacer");
    let seeded = seed(&user);
    let mut store = store_for(&user);
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    sync_session(&mut session, &mut store, &user).await.unwrap();
    let inbox = store.folder_by_path(&user, "INBOX").unwrap().unwrap();
    let on_server = |path: &str| Imap::login(&user).unwrap().message_count(path).unwrap() as usize;

    // Durante la espera, una sincronización ni la envía ni trae el mensaje de vuelta.
    let kind = store.trash_kind(&user, inbox.id, &[1]).unwrap();
    let task = store.enqueue_held_task(&user, &kind, 600).unwrap();
    let report = sync_session(&mut session, &mut store, &user).await.unwrap();
    assert_eq!((report.tasks.done, report.added()), (0, 0));
    assert_eq!(store.message_count(inbox.id).unwrap(), seeded as u64 - 1);
    assert_eq!((on_server("INBOX"), on_server("Trash")), (seeded, 0));

    // Deshecha: vuelve sin descargar nada, y el servidor sigue igual.
    assert!(store.undo_tasks(&user, &[task.id]).unwrap().is_some());
    assert_eq!(store.message_count(inbox.id).unwrap(), seeded as u64);
    let report = sync_session(&mut session, &mut store, &user).await.unwrap();
    assert_eq!((report.tasks.done, report.added()), (0, 0));
    assert_eq!((on_server("INBOX"), on_server("Trash")), (seeded, 0));

    // Pasada la espera se envía, y ya no hay vuelta atrás.
    let task = store.enqueue_held_task(&user, &kind, 1).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    sync_session(&mut session, &mut store, &user).await.unwrap();
    session.logout().await.unwrap();
    assert_eq!(store.undo_tasks(&user, &[task.id]).unwrap(), None);
    assert_eq!((on_server("INBOX"), on_server("Trash")), (seeded - 1, 1));
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn a_message_limit_keeps_only_the_newest_of_each_folder() {
    let user = unique_user("limite");
    let seeded = seed(&user) as u32;
    let mut store = store_for(&user);
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    let options = SyncOptions {
        max_messages_per_folder: Some(4),
        ..SyncOptions::default()
    };
    let report = sync_session_with(&mut session, &mut store, &user, options)
        .await
        .unwrap();
    assert_eq!(report.added(), 4);
    let inbox = store.folder_by_path(&user, "INBOX").unwrap().unwrap();
    let newest: Vec<u32> = (seeded - 3..=seeded).collect();
    assert_eq!(store.uids(inbox.id).unwrap(), newest);

    // Sin cambios en el servidor, la segunda pasada no compara nada.
    let report = sync_session_with(&mut session, &mut store, &user, options)
        .await
        .unwrap();
    assert!(report.folders.iter().all(|folder| folder.unchanged));

    // Al llegar un mensaje, la ventana se desplaza: entra el nuevo y sale el más antiguo.
    let raw = cuelebre_testkit::to_crlf(
        &std::fs::read(&cuelebre_testkit::fixture_paths().unwrap()[0]).unwrap(),
    );
    Imap::login(&user)
        .unwrap()
        .append("INBOX", "", None, &raw)
        .unwrap();
    let report = sync_session_with(&mut session, &mut store, &user, options)
        .await
        .unwrap();
    session.logout().await.unwrap();
    let inbox_report = report
        .folders
        .iter()
        .find(|folder| folder.path == "INBOX")
        .unwrap();
    assert_eq!((inbox_report.added, inbox_report.removed), (1, 1));
    let newest: Vec<u32> = (seeded - 2..=seeded + 1).collect();
    assert_eq!(store.uids(inbox.id).unwrap(), newest);
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn a_wake_up_sends_a_new_task_without_waiting_for_the_next_poll() {
    use std::sync::Arc;
    use std::time::Duration;

    let user = unique_user("despertar");
    seed(&user);
    // Dos conexiones a la misma base de datos: la que sincroniza y la de la interfaz.
    let path = std::env::temp_dir().join(format!("cuelebre-{user}.db"));
    let ui = Store::open(&path).unwrap();
    ui.upsert_account(&user, &user, "").unwrap();
    let mut ui = ui;

    let wake = Arc::new(tokio::sync::Notify::new());
    let (events_tx, mut events) = tokio::sync::mpsc::unbounded_channel();
    let watcher = tokio::spawn({
        let (user, path, wake) = (user.clone(), path.clone(), wake.clone());
        async move {
            let mut store = Store::open(&path).unwrap();
            let config = config(&user, Security::Tls);
            // El repaso periódico queda muy lejos: solo el aviso puede despertarla.
            let poll = Duration::from_secs(600);
            watch_account_woken(
                &config,
                &mut store,
                &user,
                poll,
                SyncOptions::default(),
                &wake,
                |event| {
                    let _ = events_tx.send(event);
                },
            )
            .await
        }
    });
    let mut next_sync = async || {
        loop {
            let event = tokio::time::timeout(Duration::from_secs(20), events.recv()).await;
            match event.expect("la cuenta no reaccionó a tiempo").unwrap() {
                WatchEvent::Progress(_) => {}
                WatchEvent::Synced(report) => break report,
                WatchEvent::Disconnected { error, .. } => panic!("conexión perdida: {error}"),
            }
        }
    };
    next_sync().await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let inbox = ui.folder_by_path(&user, "INBOX").unwrap().unwrap();
    ui.enqueue_task(&user, &mark(inbox.id, &[1], Mark::Flagged, true))
        .unwrap();
    assert!(!server_flags(&user, "INBOX", 1).contains("\\Flagged"));
    let started = std::time::Instant::now();
    wake.notify_one();
    let report = next_sync().await;
    assert_eq!(report.tasks.done, 1);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(server_flags(&user, "INBOX", 1).contains("\\Flagged"));

    watcher.abort();
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn a_first_sync_reports_progress_starting_with_the_inbox() {
    use cuelebre_sync::sync::{SyncProgress, sync_session_reporting};

    let user = unique_user("progreso");
    let mut imap = Imap::login(&user).unwrap();
    // Más de un lote en la bandeja, y otro mensaje en una carpeta que va antes por nombre.
    for number in 0..30 {
        let raw = format!("Subject: n {number}\r\nMessage-ID: <n{number}@x>\r\n\r\nhola\r\n");
        imap.append("INBOX", "", None, raw.as_bytes()).unwrap();
    }
    imap.append(
        "Archive",
        "",
        None,
        b"Subject: viejo\r\nMessage-ID: <v@x>\r\n\r\nhola\r\n",
    )
    .unwrap();

    let mut store = store_for(&user);
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    let mut seen: Vec<SyncProgress> = Vec::new();
    let report = sync_session_reporting(
        &mut session,
        &mut store,
        &user,
        SyncOptions::default(),
        &mut |progress| seen.push(progress),
    )
    .await
    .unwrap();

    assert_eq!(report.added(), 31);
    // La lista de carpetas se anuncia antes de descargar nada.
    assert_eq!(seen[0].folder, None);
    assert!(seen[0].folder_count > 1);
    let batches: Vec<_> = seen[1..]
        .iter()
        .map(|p| {
            (
                p.folder.as_deref().unwrap(),
                p.folder_done,
                p.folder_total,
                p.added,
            )
        })
        .collect();
    assert_eq!(
        batches,
        [
            ("INBOX", 25, 30, 25),
            ("INBOX", 30, 30, 30),
            ("Archive", 1, 1, 31)
        ]
    );

    // Una pasada sin novedades no avisa de nada.
    seen.clear();
    sync_session_reporting(
        &mut session,
        &mut store,
        &user,
        SyncOptions::default(),
        &mut |progress| seen.push(progress),
    )
    .await
    .unwrap();
    assert!(seen.is_empty(), "{seen:?}");
    session.logout().await.unwrap();
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn a_message_can_be_fetched_whole_without_marking_it_seen() {
    let user = unique_user("descarga");
    let raw = cuelebre_testkit::to_crlf(
        &std::fs::read(
            cuelebre_testkit::fixture_paths()
                .unwrap()
                .into_iter()
                .find(|path| path.ends_with("03-adjunto.eml"))
                .unwrap(),
        )
        .unwrap(),
    );
    Imap::login(&user)
        .unwrap()
        .append("INBOX", "", None, &raw)
        .unwrap();
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    let fetched = session.fetch_raw("INBOX", 1).await.unwrap().unwrap();
    let missing = session.fetch_raw("INBOX", 99).await.unwrap();
    session.logout().await.unwrap();
    assert!(missing.is_none());
    let contents = cuelebre_core::mime::attachment_contents(&fetched);
    assert_eq!(contents, cuelebre_core::mime::attachment_contents(&raw));
    assert!(!contents.is_empty());
    assert!(!server_flags(&user, "INBOX", 1).contains("\\Seen"));
}

/// Lo que hay en la carpeta de borradores del servidor, visto por otro cliente.
fn server_drafts(user: &str) -> Vec<String> {
    let mut imap = Imap::login(user).unwrap();
    imap.command("SELECT Drafts").unwrap();
    let listed = imap
        .command("UID FETCH 1:* (FLAGS BODY.PEEK[])")
        .unwrap()
        .join("\n");
    listed
        .split(" FETCH (")
        .skip(1)
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn a_draft_is_uploaded_replaced_and_discarded() {
    use cuelebre_core::{DraftContent, NewAttachment};

    let user = unique_user("borrador");
    Imap::login(&user).unwrap();
    let settings = config(&user, Security::Tls);
    let mut store = store_for(&user);
    sync_account(&settings, &mut store, &user).await.unwrap();

    let written = |text: &str| DraftContent {
        // La segunda dirección está a medio escribir: no debe estorbar.
        to: vec![address("bea@cuelebre.test"), address("car")],
        bcc: vec![address("oculto@cuelebre.test")],
        subject: "Plan".into(),
        text: text.into(),
        ..DraftContent::default()
    };
    let id = store
        .save_draft(None, &user, &written("primera versión"))
        .unwrap();
    store
        .add_draft_attachment(
            id,
            &NewAttachment {
                filename: "plan.txt".into(),
                content_type: "text/plain".into(),
                content_id: None,
                data: b"contenido".to_vec(),
            },
        )
        .unwrap();

    // Mientras se escribe, el servidor no se entera.
    sync_account(&settings, &mut store, &user).await.unwrap();
    assert!(server_drafts(&user).is_empty());

    store.release_draft(id).unwrap();
    sync_account(&settings, &mut store, &user).await.unwrap();
    let uploaded = server_drafts(&user);
    assert_eq!(uploaded.len(), 1);
    for expected in ["\\Draft", "bea@cuelebre.test", "oculto@", "plan.txt"] {
        assert!(
            uploaded[0].contains(expected),
            "{expected}: {}",
            uploaded[0]
        );
    }
    let folder = store.folder_by_path(&user, "Drafts").unwrap().unwrap();
    let message = store.messages(folder.id, 10, 0).unwrap().remove(0);
    assert!(message.flags.draft && message.has_attachments);
    assert_eq!(store.draft_of_message(message.id).unwrap(), Some(id));

    // Una versión nueva sustituye a la anterior. Al no estar abierto, la copia
    // del servidor basta.
    store
        .save_draft(Some(id), &user, &written("segunda"))
        .unwrap();
    store.close_draft(id).unwrap();
    sync_account(&settings, &mut store, &user).await.unwrap();
    assert_eq!(server_drafts(&user).len(), 1);
    assert_eq!(store.message_count(folder.id).unwrap(), 1);
    assert_eq!(
        store.messages(folder.id, 1, 0).unwrap()[0].snippet,
        "segunda"
    );
    assert!(store.draft(id).unwrap().is_none());

    // Reabierto desde el servidor y descartado, desaparece de los dos sitios.
    let summary = store.messages(folder.id, 1, 0).unwrap().remove(0);
    let message_id = store.reply_context(summary.id).unwrap().unwrap().message_id;
    let id = store
        .import_draft(&user, &written("segunda"), &[], message_id.as_deref())
        .unwrap();
    store.discard_draft(id).unwrap();
    assert_eq!(store.message_count(folder.id).unwrap(), 0);
    sync_account(&settings, &mut store, &user).await.unwrap();
    assert!(server_drafts(&user).is_empty());
    assert!(store.draft(id).unwrap().is_none());
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn deleting_by_message_id_touches_nothing_else() {
    let user = unique_user("porid");
    seed(&user);
    let message = |id: &str| format!("Message-ID: <{id}>\r\nFrom: a@x.test\r\n\r\nhola\r\n");
    let mut imap = Imap::login(&user).unwrap();
    for id in ["uno@x.test", "dos@x.test"] {
        imap.append("Drafts", "", None, message(id).as_bytes())
            .unwrap();
    }
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    for harmless in ["", "nadie@x.test", "x\" ALL \"", "a b"] {
        session
            .delete_by_message_id("Drafts", harmless, None)
            .await
            .unwrap();
    }
    assert_eq!(imap.message_count("Drafts").unwrap(), 2);
    session
        .delete_by_message_id("Drafts", "uno@x.test", None)
        .await
        .unwrap();
    assert_eq!(imap.message_count("Drafts").unwrap(), 1);
    // Como en Gmail: pasando por la papelera, sin dejar rastro en ella.
    session
        .delete_by_message_id("Drafts", "dos@x.test", Some("Trash"))
        .await
        .unwrap();
    assert_eq!(imap.message_count("Drafts").unwrap(), 0);
    assert_eq!(imap.message_count("Trash").unwrap(), 0);
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn searching_the_server_brings_what_was_not_downloaded() {
    let user = unique_user("buscar");
    let seeded = seed(&user) as u32;
    let mut other = Imap::login(&user).unwrap();
    other
        .append(
            "Trash",
            "",
            None,
            b"Subject: Informe tirado\r\nMessage-ID: <tirado@x>\r\n\r\ninforme\r\n",
        )
        .unwrap();
    for n in 0..2 {
        let filler = format!("Subject: otro {n}\r\nMessage-ID: <otro{n}@x>\r\n\r\nnada\r\n");
        other.append("Trash", "", None, filler.as_bytes()).unwrap();
    }
    let mut store = store_for(&user);
    let mut session = ImapSession::connect(&config(&user, Security::Tls))
        .await
        .unwrap();
    let options = SyncOptions {
        max_messages_per_folder: Some(2),
        ..SyncOptions::default()
    };
    sync_session_with(&mut session, &mut store, &user, options)
        .await
        .unwrap();
    let inbox = store.folder_by_path(&user, "INBOX").unwrap().unwrap();
    assert_eq!(store.uids(inbox.id).unwrap(), [seeded - 1, seeded]);
    let subjects = |store: &Store, query: &str| -> Vec<String> {
        store
            .search_threads(&user, query, 10)
            .unwrap()
            .into_iter()
            .map(|found| found.thread.subject)
            .collect()
    };
    let today = store.today().unwrap();
    let parse = |query: &str| cuelebre_core::query::parse(query, today).unwrap().unwrap();

    // Lo antiguo no está guardado; el servidor lo encuentra y se descarga.
    assert!(subjects(&store, "informe").is_empty());
    let mut told = Vec::new();
    let added = search_server(
        &mut session,
        &mut store,
        &user,
        &parse("informe"),
        &mut |n| told.push(n),
    )
    .await
    .unwrap();
    assert_eq!((added, &told[..]), (1, &[1][..]));
    assert_eq!(subjects(&store, "informe"), ["Informe trimestral"]);
    assert_eq!(subjects(&store, "has:attachment informe").len(), 1);

    // Repetir la búsqueda no descarga nada dos veces.
    let again = search_server(
        &mut session,
        &mut store,
        &user,
        &parse("informe"),
        &mut |_| {},
    )
    .await
    .unwrap();
    assert_eq!(again, 0);

    // La papelera, solo si se pide. Tildes y plurales, como en local.
    let added = search_server(
        &mut session,
        &mut store,
        &user,
        &parse("in:trash informes"),
        &mut |_| {},
    )
    .await
    .unwrap();
    assert_eq!(added, 1);
    assert_eq!(subjects(&store, "in:trash informe"), ["Informe tirado"]);
    let added = search_server(
        &mut session,
        &mut store,
        &user,
        &parse("(asunto:presentación de:\"x\\ y\") OR otoño"),
        &mut |_| {},
    )
    .await
    .unwrap();
    assert_eq!(added, 1);
    assert_eq!(subjects(&store, "presentaciones").len(), 1);
    // Lo que el servidor no sabe buscar no es un error.
    let added = search_server(
        &mut session,
        &mut store,
        &user,
        &parse("has:attachment"),
        &mut |_| {},
    )
    .await
    .unwrap();
    assert_eq!(added, 0);

    // Al llegar correo, lo encontrado sigue ahí aunque la ventana se mueva…
    other
        .append(
            "INBOX",
            "",
            None,
            b"Subject: recien llegado\r\nMessage-ID: <nuevo-b@x>\r\n\r\nhola\r\n",
        )
        .unwrap();
    sync_session_with(&mut session, &mut store, &user, options)
        .await
        .unwrap();
    let uids = store.uids(inbox.id).unwrap();
    assert!(
        [2, 3, seeded, seeded + 1]
            .iter()
            .all(|uid| uids.contains(uid)),
        "{uids:?}"
    );
    assert!(!uids.contains(&1));
    assert_eq!(subjects(&store, "informe"), ["Informe trimestral"]);

    // …y si se borra o se marca en el servidor, aquí también.
    other.command("SELECT INBOX").unwrap();
    other.command("UID STORE 2 +FLAGS (\\Flagged)").unwrap();
    other.command("UID STORE 3 +FLAGS (\\Deleted)").unwrap();
    other.command("EXPUNGE").unwrap();
    sync_session_with(&mut session, &mut store, &user, options)
        .await
        .unwrap();
    session.logout().await.unwrap();
    let uids = store.uids(inbox.id).unwrap();
    assert!(uids.contains(&2) && !uids.contains(&3), "{uids:?}");
    assert!(subjects(&store, "informe").is_empty());
    assert_eq!(subjects(&store, "is:starred").len(), 1);
}

#[tokio::test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
async fn an_account_is_checked_before_it_is_saved() {
    use cuelebre_sync::account::{AccountSettings, AuthMethod, Server};
    use cuelebre_sync::discover::{CheckError, check};
    let user = unique_user("comprobar");
    let settings = AccountSettings {
        imap: Server {
            host: "127.0.0.1".into(),
            port: 31143,
            security: Security::None,
        },
        smtp: Server {
            host: "127.0.0.1".into(),
            port: 31587,
            security: Security::StartTls,
        },
        auth: AuthMethod::Password,
        username: None,
        max_messages_per_folder: None,
        skip_virtual_folders: false,
        accept_invalid_certs: true,
    };
    let auth = |password: &str| Auth::Password {
        user: user.clone(),
        password: password.into(),
    };
    check(&settings, auth(PASSWORD)).await.unwrap();
    assert!(matches!(
        check(&settings, auth("otra")).await,
        Err(CheckError::Incoming(ImapError::Auth(_)))
    ));
    // Si solo falla la salida, se dice cuál de los dos es.
    let closed = AccountSettings {
        smtp: Server {
            port: 31999,
            ..settings.smtp.clone()
        },
        ..settings.clone()
    };
    let error = check(&closed, auth(PASSWORD)).await.unwrap_err();
    assert!(matches!(error, CheckError::Outgoing(_)), "{error}");
    assert!(!error.to_string().contains(PASSWORD));
}
