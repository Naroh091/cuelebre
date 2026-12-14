// SPDX-License-Identifier: GPL-3.0-only

//! Pruebas de conexión y sincronización contra el servidor de correo local.
//!
//! Cada prueba usa una cuenta propia, así que pueden ejecutarse en paralelo y
//! repetirse sin reiniciar el servidor.

use cuelebre_core::{FolderRole, Store};
use cuelebre_sync::imap::{Auth, ImapConfig, ImapError, ImapSession, Security};
use cuelebre_sync::sync::{sync_account, sync_session};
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
