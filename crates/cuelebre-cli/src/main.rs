// SPDX-License-Identifier: GPL-3.0-only

//! Línea de órdenes de Cuelebre.
//!
//! De momento es una herramienta de desarrollo para probar el núcleo: abre la
//! base de datos directamente. La CLI definitiva (COE-45) hablará con el
//! anfitrión por su socket, como describe el ADR 0002.

use std::process::ExitCode;

use cuelebre_core::Store;
use cuelebre_sync::imap::{Auth, ImapConfig, Security};

const USAGE: &str = "\
Uso:
  cuelebre sync <base.db> <usuario> <servidor> <puerto> [tls|starttls|none] [--accept-invalid-certs]
  cuelebre search <base.db> <usuario> <consulta...>
  cuelebre --version

La contraseña de `sync` se lee de la variable de entorno CUELEBRE_PASSWORD.
";

type AnyResult<T> = Result<T, Box<dyn std::error::Error>>;

async fn sync(args: &[String]) -> AnyResult<()> {
    let [db, user, host, port, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    let accept_invalid_certs = rest.iter().any(|arg| arg == "--accept-invalid-certs");
    let security = match rest
        .iter()
        .find(|arg| !arg.starts_with("--"))
        .map(String::as_str)
    {
        None | Some("tls") => Security::Tls,
        Some("starttls") => Security::StartTls,
        Some("none") => Security::None,
        Some(other) => return Err(format!("seguridad desconocida: {other}").into()),
    };
    let password = std::env::var("CUELEBRE_PASSWORD")
        .map_err(|_| "falta la variable de entorno CUELEBRE_PASSWORD")?;
    let config = ImapConfig {
        host: host.clone(),
        port: port
            .parse()
            .map_err(|_| format!("puerto no válido: {port}"))?,
        security,
        auth: Auth::Password {
            user: user.clone(),
            password,
        },
        accept_invalid_certs,
    };

    let mut store = Store::open(db)?;
    store.upsert_account(user, user, "")?;
    let started = std::time::Instant::now();
    let report = cuelebre_sync::sync::sync_account(&config, &mut store, user).await?;
    for folder in &report.folders {
        if folder.unchanged {
            println!("{}: sin cambios", folder.path);
        } else {
            println!(
                "{}: {} nuevos, {} con marcas cambiadas, {} borrados",
                folder.path, folder.added, folder.flags_updated, folder.removed
            );
        }
    }
    println!("Sincronizado en {:.1} s.", started.elapsed().as_secs_f32());
    Ok(())
}

fn search(args: &[String]) -> AnyResult<()> {
    let [db, user, query @ ..] = args else {
        return Err(USAGE.into());
    };
    let store = Store::open(db)?;
    let results = store.search(user, &query.join(" "), 20)?;
    for message in &results {
        let sender = message
            .from
            .first()
            .map(|from| from.name.clone().unwrap_or_else(|| from.email.clone()))
            .unwrap_or_default();
        println!("{} | {} | {}", sender, message.subject, message.snippet);
    }
    println!("{} resultados.", results.len());
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("sync") => sync(&args[1..]).await,
        Some("search") => search(&args[1..]),
        Some("--version") => {
            println!("cuelebre {}", cuelebre_core::VERSION);
            Ok(())
        }
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
