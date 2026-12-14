// SPDX-License-Identifier: GPL-3.0-only

//! Comprueba que el entorno de pruebas de correo funciona de extremo a extremo.
//!
//! Estas pruebas necesitan el servidor local y están desactivadas por defecto:
//!
//! ```text
//! cargo xtask mail reset
//! cargo test --workspace -- --ignored
//! ```

use cuelebre_testkit::{FIXTURES_USER, Imap};

#[test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
fn server_offers_the_extensions_the_sync_engine_relies_on() {
    let capabilities = Imap::login(FIXTURES_USER).unwrap().capabilities().unwrap();
    for required in [
        "IDLE",
        "CONDSTORE",
        "QRESYNC",
        "UIDPLUS",
        "MOVE",
        "SPECIAL-USE",
        "ESEARCH",
    ] {
        assert!(
            capabilities.iter().any(|cap| cap == required),
            "falta {required}"
        );
    }
}

#[test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
fn fixtures_are_loaded_and_special_folders_exist() {
    let mut imap = Imap::login(FIXTURES_USER).unwrap();
    let expected = cuelebre_testkit::fixture_paths().unwrap().len() as u32;
    assert_eq!(imap.message_count("INBOX").unwrap(), expected);

    let folders = imap.command("LIST \"\" \"*\"").unwrap().join("\n");
    for special_use in ["\\Drafts", "\\Sent", "\\Trash", "\\Junk", "\\Archive"] {
        assert!(
            folders.contains(special_use),
            "falta la carpeta {special_use}"
        );
    }
}

#[test]
#[ignore = "necesita el servidor de correo local (cargo xtask mail reset)"]
fn submitted_mail_is_captured_instead_of_sent() {
    let subject = format!("envio-{}", std::process::id());
    let message = format!(
        "From: {FIXTURES_USER}\nTo: externo@example.test\nSubject: {subject}\n\n.linea con punto\n"
    );
    cuelebre_testkit::submit(
        FIXTURES_USER,
        FIXTURES_USER,
        &["externo@example.test"],
        message.as_bytes(),
    )
    .unwrap();

    let found = cuelebre_testkit::mailpit_search(&format!("subject:{subject}")).unwrap();
    assert!(
        found.contains(&subject),
        "Mailpit no recibió el mensaje: {found}"
    );
    assert!(
        found.contains("\"messages_count\":1"),
        "resultado inesperado: {found}"
    );
}
