// SPDX-License-Identifier: GPL-3.0-only

//! Línea de órdenes de Cuelebre.
//!
//! Tiene dos clases de órdenes. Las de uso diario (leer, buscar, borradores,
//! ordenar) hablan con el anfitrión por su socket, como describe el ADR 0002,
//! y están en `remote`. Las de puesta en marcha (dar de alta una cuenta,
//! sincronizar a mano, hacer de anfitrión) abren la base de datos que se les
//! indica.

mod daemon;
mod remote;

use std::process::ExitCode;

use std::time::{Duration, Instant};

use cuelebre_core::Store;
use cuelebre_sync::account::{
    AccountSettings, AuthMethod, Keychain, SecretStore, Server, credentials,
};
use cuelebre_sync::imap::{Auth, ImapConfig, ImapError, Security};
use cuelebre_sync::oauth::OAuthClient;
use cuelebre_sync::sync::{AccountReport, SyncError, SyncOptions, WatchEvent};

const USAGE: &str = "\
Uso, con Cuelebre abierto o con `cuelebre daemon` en marcha:
  cuelebre accounts
  cuelebre folders <cuenta>
  cuelebre threads <cuenta> [--folder N] [--limit N] [--offset N]
  cuelebre search <consulta...> [--account <cuenta>] [--limit N]
  cuelebre read <hilo> [--full]
  cuelebre attachment <mensaje> <posición>
  cuelebre draft <cuenta> --to <dirección> [--cc <dirección>] [--subject <asunto>]
                 [--reply-to <mensaje>] [--text <texto>]     (sin --text, el texto se lee de la entrada)
  cuelebre send <borrador>
  cuelebre archive <hilo>
  cuelebre move <hilo> <carpeta>
  cuelebre mark <hilo> read|unread|flagged|unflagged
  cuelebre trash <hilo>
  cuelebre tools
  cuelebre call <herramienta> ['<argumentos en JSON>']

  Todas admiten --json. La clave se crea en Preferencias › Agentes y va en la
  variable CUELEBRE_TOKEN; decide qué se puede hacer y sobre qué cuentas.
  Enviar y borrar no se hacen hasta que lo confirmas en la aplicación.

Puesta en marcha, sobre una base de datos:
  cuelebre daemon <base.db>
  cuelebre login gmail <base.db> [correo]
  cuelebre login password <base.db> <correo> <imap> <puerto> <smtp> <puerto>
  cuelebre login list <base.db>
  cuelebre logout <base.db> <cuenta>
  cuelebre sync <base.db> <cuenta> [--max N | --all]
  cuelebre watch <base.db> <cuenta> [--max N | --all]
  cuelebre --version

  `daemon` atiende a los agentes y sincroniza las cuentas guardadas cuando la
  aplicación está cerrada.
  `login gmail` abre el navegador para iniciar sesión con Google. Necesita los
  datos de una aplicación OAuth de escritorio en las variables de entorno
  CUELEBRE_GOOGLE_CLIENT_ID y CUELEBRE_GOOGLE_CLIENT_SECRET (docs/gmail-oauth.md).
  `login password` guarda una cuenta IMAP con la contraseña de CUELEBRE_PASSWORD.
  Los secretos se guardan en el llavero del sistema, nunca en la base de datos.
  `--max N` limita los mensajes por carpeta; `--all` los trae todos.

Sin cuenta guardada, para pruebas:
  cuelebre sync|watch <base.db> <usuario> <servidor> <puerto> [tls|starttls|none] [--accept-invalid-certs]
  La contraseña se lee de CUELEBRE_PASSWORD.
";

const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

pub(crate) type AnyResult<T> = Result<T, Box<dyn std::error::Error>>;

/// Interpreta los argumentos comunes de `sync` y `watch`.
fn connection(args: &[String]) -> AnyResult<(&str, &str, ImapConfig)> {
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
    Ok((db, user, config))
}

fn print_progress(progress: &cuelebre_sync::sync::SyncProgress) {
    if let Some(folder) = &progress.folder {
        println!(
            "{folder}: {}/{} (carpeta {} de {})",
            progress.folder_done,
            progress.folder_total,
            progress.folder_number,
            progress.folder_count
        );
    }
}

fn print_report(report: &AccountReport, quiet_when_unchanged: bool) {
    for folder in &report.folders {
        if folder.unchanged {
            if !quiet_when_unchanged {
                println!("{}: sin cambios", folder.path);
            }
        } else if !quiet_when_unchanged || folder.added + folder.flags_updated + folder.removed > 0
        {
            println!(
                "{}: {} nuevos, {} con marcas cambiadas, {} borrados",
                folder.path, folder.added, folder.flags_updated, folder.removed
            );
        }
    }
}

fn google_client() -> AnyResult<OAuthClient> {
    let client_id = std::env::var("CUELEBRE_GOOGLE_CLIENT_ID").map_err(
        |_| "falta la variable de entorno CUELEBRE_GOOGLE_CLIENT_ID (ver docs/gmail-oauth.md)",
    )?;
    Ok(OAuthClient {
        client_id,
        client_secret: std::env::var("CUELEBRE_GOOGLE_CLIENT_SECRET").ok(),
    })
}

async fn login_gmail(args: &[String]) -> AnyResult<()> {
    let [db, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    let client = google_client()?;
    let (email, settings) = cuelebre_sync::account::login_gmail(
        &client,
        rest.first().map(String::as_str),
        &Keychain,
        LOGIN_TIMEOUT,
        |url| {
            println!("Abre esta dirección en tu navegador para iniciar sesión con Google:\n");
            println!("{url}\n");
            println!("Esperando a que termines en el navegador…");
            cuelebre_sync::account::open_in_browser(url);
        },
    )
    .await?;
    let store = Store::open(db)?;
    store.upsert_account(&email, &email, "")?;
    store.set_account_settings(&email, "gmail", &settings.to_json()?)?;
    println!("Cuenta {email} guardada. Para traer el correo:\n  cuelebre sync {db} {email}");
    Ok(())
}

fn login_password(args: &[String]) -> AnyResult<()> {
    let [db, email, imap_host, imap_port, smtp_host, smtp_port] = args else {
        return Err(USAGE.into());
    };
    let password = std::env::var("CUELEBRE_PASSWORD")
        .map_err(|_| "falta la variable de entorno CUELEBRE_PASSWORD")?;
    let server = |host: &String, port: &String, implicit_tls: u16| -> AnyResult<Server> {
        let port: u16 = port
            .parse()
            .map_err(|_| format!("puerto no válido: {port}"))?;
        Ok(Server {
            host: host.clone(),
            port,
            security: if port == implicit_tls {
                Security::Tls
            } else {
                Security::StartTls
            },
        })
    };
    let settings = AccountSettings {
        imap: server(imap_host, imap_port, 993)?,
        smtp: server(smtp_host, smtp_port, 465)?,
        auth: AuthMethod::Password,
        username: None,
        max_messages_per_folder: None,
        skip_virtual_folders: false,
        accept_invalid_certs: false,
    };
    Keychain.set(email, &password)?;
    let store = Store::open(db)?;
    store.upsert_account(email, email, "")?;
    store.set_account_settings(email, "imap", &settings.to_json()?)?;
    println!("Cuenta {email} guardada.");
    Ok(())
}

fn accounts(args: &[String]) -> AnyResult<()> {
    let [db] = args else {
        return Err(USAGE.into());
    };
    let store = Store::open(db)?;
    let accounts = store.accounts()?;
    for account in &accounts {
        println!("{} ({})", account.id, account.provider);
    }
    if accounts.is_empty() {
        println!("No hay cuentas. Añade una con `cuelebre login`.");
    }
    Ok(())
}

fn logout(args: &[String]) -> AnyResult<()> {
    let [db, account] = args else {
        return Err(USAGE.into());
    };
    let mut store = Store::open(db)?;
    Keychain.delete(account)?;
    store.delete_account(account)?;
    println!("Cuenta {account} y su correo guardado, borrados de este equipo.");
    Ok(())
}

/// Una cuenta guardada, lista para conectar.
pub(crate) struct Saved {
    pub(crate) id: String,
    pub(crate) email: String,
    settings: AccountSettings,
    pub(crate) options: SyncOptions,
    pub(crate) client: Option<OAuthClient>,
}

impl Saved {
    /// Lee `<cuenta> [--max N | --all]` y carga los ajustes guardados.
    pub(crate) fn load(store: &Store, args: &[String]) -> AnyResult<Self> {
        let [account, flags @ ..] = args else {
            return Err(USAGE.into());
        };
        let saved = store.account(account)?.ok_or_else(|| {
            format!("no hay ninguna cuenta «{account}»; añádela con `cuelebre login`")
        })?;
        if saved.settings == "{}" {
            return Err(format!(
                "la cuenta «{account}» no tiene ajustes de conexión guardados; \
                 añádela con `cuelebre login`"
            )
            .into());
        }
        let settings = AccountSettings::from_json(&saved.settings)?;
        let mut options = settings.sync_options();
        match flags {
            [] => {}
            [flag] if flag == "--all" => options.max_messages_per_folder = None,
            [flag, count] if flag == "--max" => {
                options.max_messages_per_folder = Some(
                    count
                        .parse()
                        .map_err(|_| format!("número no válido: {count}"))?,
                );
            }
            _ => return Err(USAGE.into()),
        }
        let client = match &settings.auth {
            AuthMethod::OAuth { provider } if provider == "google" => Some(google_client()?),
            _ => None,
        };
        Ok(Self {
            id: saved.id,
            email: saved.email,
            settings,
            options,
            client,
        })
    }

    /// Configuración IMAP con credenciales recién renovadas.
    pub(crate) async fn imap_config(&self) -> AnyResult<ImapConfig> {
        let auth = credentials(
            &self.id,
            &self.email,
            &self.settings,
            &Keychain,
            self.client.as_ref(),
        )
        .await?;
        Ok(self.settings.imap_config(auth))
    }
}

/// Verdadero si los argumentos son `<base.db> <cuenta> [opciones]` y no la
/// forma de pruebas con servidor y puerto.
fn uses_saved_account(args: &[String]) -> bool {
    args.get(2).is_none_or(|arg| arg.starts_with("--"))
}

async fn sync_saved(args: &[String]) -> AnyResult<()> {
    let [db, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    let mut store = Store::open(db)?;
    let saved = Saved::load(&store, rest)?;
    let config = saved.imap_config().await?;
    let started = Instant::now();
    let report =
        cuelebre_sync::sync::sync_account_with(&config, &mut store, &saved.id, saved.options)
            .await?;
    print_report(&report, false);
    println!("Sincronizado en {:.1} s.", started.elapsed().as_secs_f32());
    Ok(())
}

async fn watch_saved(args: &[String]) -> AnyResult<()> {
    let [db, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    let mut store = Store::open(db)?;
    let saved = Saved::load(&store, rest)?;
    println!("Vigilando {}. Ctrl+C para salir.", saved.email);
    let mut first = true;
    loop {
        // Los testigos de acceso caducan: cada conexión nueva pide uno.
        let config = saved.imap_config().await?;
        let connected = Instant::now();
        let result = cuelebre_sync::sync::watch_account_with(
            &config,
            &mut store,
            &saved.id,
            cuelebre_sync::sync::DEFAULT_POLL_INTERVAL,
            saved.options,
            |event| match event {
                WatchEvent::Progress(progress) => print_progress(&progress),
                WatchEvent::Synced(report) => {
                    print_report(&report, !first);
                    first = false;
                }
                WatchEvent::Disconnected { error, retry_in } => {
                    eprintln!(
                        "conexión perdida ({error}); reintento en {} s",
                        retry_in.as_secs()
                    );
                }
            },
        )
        .await;
        match result {
            // Rechazo con un testigo que llevaba un rato en uso: ha caducado.
            Err(SyncError::Imap(ImapError::Auth(_)))
                if saved.client.is_some() && connected.elapsed() > Duration::from_secs(60) => {}
            Err(error) => return Err(error.into()),
            Ok(never) => match never {},
        }
    }
}

async fn sync(args: &[String]) -> AnyResult<()> {
    if uses_saved_account(args) {
        return sync_saved(args).await;
    }
    let (db, user, config) = connection(args)?;
    let mut store = Store::open(db)?;
    store.upsert_account(user, user, "")?;
    let started = Instant::now();
    let report = cuelebre_sync::sync::sync_account(&config, &mut store, user).await?;
    print_report(&report, false);
    println!("Sincronizado en {:.1} s.", started.elapsed().as_secs_f32());
    Ok(())
}

async fn watch(args: &[String]) -> AnyResult<()> {
    if uses_saved_account(args) {
        return watch_saved(args).await;
    }
    let (db, user, config) = connection(args)?;
    let mut store = Store::open(db)?;
    store.upsert_account(user, user, "")?;
    println!("Vigilando {user}. Ctrl+C para salir.");
    let mut first = true;
    let result = cuelebre_sync::sync::watch_account(
        &config,
        &mut store,
        user,
        cuelebre_sync::sync::DEFAULT_POLL_INTERVAL,
        |event| match event {
            WatchEvent::Progress(progress) => print_progress(&progress),
            WatchEvent::Synced(report) => {
                print_report(&report, !first);
                first = false;
            }
            WatchEvent::Disconnected { error, retry_in } => {
                eprintln!(
                    "conexión perdida ({error}); reintento en {} s",
                    retry_in.as_secs()
                );
            }
        },
    )
    .await;
    match result {
        Err(error) => Err(error.into()),
        Ok(never) => match never {},
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("login") => match args.get(1).map(String::as_str) {
            Some("gmail") => login_gmail(&args[2..]).await,
            Some("password") => login_password(&args[2..]),
            Some("list") => accounts(&args[2..]),
            _ => Err(USAGE.into()),
        },
        Some(command) if remote::COMMANDS.contains(&command) => {
            let output = remote::run(command, &args[1..]).await;
            if output.code == 0 {
                print!("{}", output.text);
            } else if args.iter().any(|arg| arg == "--json") {
                // Con --json también el fallo va por la salida, para quien la lee.
                print!("{}", output.text);
            } else {
                eprint!("{}", output.text);
            }
            return ExitCode::from(output.code);
        }
        Some("daemon") => daemon::run(&args[1..]).await,
        Some("logout") => logout(&args[1..]),
        Some("sync") => sync(&args[1..]).await,
        Some("watch") => watch(&args[1..]).await,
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
