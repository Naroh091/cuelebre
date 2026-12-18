// SPDX-License-Identifier: GPL-3.0-only

//! Un anfitrión que solo tiene la base de datos: el de `cuelebre daemon` y el
//! de las pruebas. La aplicación de escritorio tiene el suyo, que además
//! descarga adjuntos y enseña las confirmaciones.

use std::sync::Mutex;

use cuelebre_core::Store;
use cuelebre_core::agent::{self, Outcome};
use cuelebre_core::permit::Client;
use serde_json::Value;

use crate::{Backend, Boxed, Failure, Reply};

/// Se llama con las cuentas que tienen algo nuevo que llevar al servidor.
pub type OnTouched = Box<dyn Fn(&[String]) + Send + Sync>;

pub struct StoreBackend {
    store: Mutex<Store>,
    on_touched: OnTouched,
}

impl StoreBackend {
    pub fn new(store: Store, on_touched: OnTouched) -> Self {
        Self {
            store: Mutex::new(store),
            on_touched,
        }
    }

    /// Para preparar o mirar la base de datos desde una prueba.
    pub fn with_store<T>(&self, run: impl FnOnce(&mut Store) -> T) -> Option<T> {
        self.store.lock().ok().map(|mut store| run(&mut store))
    }
}

impl Backend for StoreBackend {
    fn authenticate(&self, token: &str) -> Option<Client> {
        self.store
            .lock()
            .ok()?
            .client_by_token(token)
            .ok()
            .flatten()
    }

    fn call<'a>(
        &'a self,
        client: &'a Client,
        name: &'a str,
        args: &'a Value,
    ) -> Boxed<'a, Result<Reply, Failure>> {
        Box::pin(async move {
            let outcome = {
                let mut store = self
                    .store
                    .lock()
                    .map_err(|_| Failure::new("internal", "la base de datos no responde"))?;
                agent::call(&mut store, client, name, args)?
            };
            match outcome {
                Outcome::Done { value, touched } => {
                    if !touched.is_empty() {
                        (self.on_touched)(&touched);
                    }
                    Ok(Reply::Done(value))
                }
                Outcome::Pending { approval, summary } => Ok(Reply::Pending { approval, summary }),
                Outcome::Attachment { .. } => Err(Failure::new(
                    "unavailable",
                    "para leer adjuntos tiene que estar abierta la aplicación",
                )),
            }
        })
    }
}
