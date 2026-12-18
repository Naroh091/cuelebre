// SPDX-License-Identifier: GPL-3.0-only

//! `cuelebre daemon`: el anfitrión para cuando la aplicación está cerrada.
//!
//! Atiende el socket y mantiene sincronizadas las cuentas guardadas, de modo
//! que un agente puede leer, buscar, dejar borradores y ordenar el correo en
//! un equipo sin ventana. Lo que pide confirmación (enviar, borrar) se queda
//! esperando hasta que alguien la da en la aplicación, y los adjuntos solo
//! se leen con ella abierta.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cuelebre_core::Store;
use cuelebre_host::local::StoreBackend;
use cuelebre_sync::imap::ImapError;
use cuelebre_sync::sync::{DEFAULT_POLL_INTERVAL, SyncError, WatchEvent, watch_account_woken};
use tokio::sync::Notify;

use crate::{AnyResult, Saved};

/// Espera antes de volver a intentar una cuenta que ha fallado.
const RETRY: Duration = Duration::from_secs(60);

/// Mantiene una cuenta al día, para siempre.
async fn keep_synced(db: String, account: String, waker: Arc<Notify>) {
    loop {
        let attempt: AnyResult<()> = async {
            let mut store = Store::open(&db)?;
            let saved = Saved::load(&store, std::slice::from_ref(&account))?;
            let config = saved.imap_config().await?;
            let connected = Instant::now();
            let result = watch_account_woken(
                &config,
                &mut store,
                &saved.id,
                DEFAULT_POLL_INTERVAL,
                saved.options,
                &waker,
                |event| match event {
                    WatchEvent::Synced(report) if report.added() > 0 => {
                        println!("{}: {} mensajes nuevos", saved.email, report.added());
                    }
                    WatchEvent::Disconnected { error, retry_in } => eprintln!(
                        "{}: conexión perdida ({error}); reintento en {} s",
                        saved.email,
                        retry_in.as_secs()
                    ),
                    _ => {}
                },
            )
            .await;
            match result {
                // Un testigo que llevaba un rato en uso ha caducado: se pide otro.
                Err(SyncError::Imap(ImapError::Auth(_)))
                    if saved.client.is_some() && connected.elapsed() > Duration::from_secs(60) =>
                {
                    Ok(())
                }
                Err(error) => Err(error.into()),
                Ok(never) => match never {},
            }
        }
        .await;
        if let Err(error) = attempt {
            eprintln!("{account}: {error}; reintento en {} s", RETRY.as_secs());
            tokio::time::sleep(RETRY).await;
        }
    }
}

pub async fn run(args: &[String]) -> AnyResult<()> {
    let [db] = args else {
        return Err("uso: cuelebre daemon <base.db>".into());
    };
    let store = Store::open(db)?;
    let accounts = store.accounts()?;
    let wakers: HashMap<String, Arc<Notify>> = accounts
        .iter()
        .map(|account| (account.id.clone(), Arc::new(Notify::new())))
        .collect();
    let socket = match std::env::var_os(cuelebre_host::SOCKET_ENV) {
        Some(path) => path.into(),
        None => cuelebre_host::socket_beside(Path::new(db)),
    };
    let to_wake = wakers.clone();
    let backend = Arc::new(StoreBackend::new(
        store,
        Box::new(move |touched| {
            for account in touched {
                if let Some(waker) = to_wake.get(account) {
                    waker.notify_one();
                }
            }
        }),
    ));
    println!(
        "Atendiendo en {} con {} cuentas. Ctrl+C para salir.",
        socket.display(),
        accounts.len()
    );
    let local = tokio::task::LocalSet::new();
    for (account, waker) in wakers {
        local.spawn_local(keep_synced(db.clone(), account, waker));
    }
    local
        .run_until(cuelebre_host::serve(&socket, backend))
        .await?;
    Ok(())
}
