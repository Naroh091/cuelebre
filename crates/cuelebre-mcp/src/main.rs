// SPDX-License-Identifier: GPL-3.0-only

//! Servidor MCP de Cuelebre: da a un agente (Claude Code, Claude Desktop,
//! Hermes…) las herramientas del correo, con los permisos de su clave.
//!
//! Es un cliente más del anfitrión (ADR 0002): no abre la base de datos, pide
//! lo que necesita por el socket de la aplicación. Cómo configurarlo está en
//! `docs/agentes.md`.

mod http;
mod server;

use std::process::ExitCode;

use cuelebre_host::{SOCKET_ENV, TOKEN_ENV};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const USAGE: &str = "\
Uso:
  cuelebre-mcp                    por la entrada y la salida (stdio)
  cuelebre-mcp --http [dirección] por HTTP en este equipo; 127.0.0.1:8765 si no se indica
  cuelebre-mcp --version

La clave del agente se crea en Preferencias › Agentes y va en la variable
CUELEBRE_TOKEN. Por HTTP, el cliente la envía además en cada petición:
Authorization: Bearer <clave>.
";

const DEFAULT_ADDRESS: &str = "127.0.0.1:8765";

async fn stdio(mut server: server::Server) -> std::io::Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(mut answer) = server.handle_text(&line).await {
            answer.push('\n');
            out.write_all(answer.as_bytes()).await?;
            out.flush().await?;
        }
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let address = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => None,
        ["--http"] => Some(DEFAULT_ADDRESS.to_owned()),
        ["--http", address] => Some((*address).to_owned()),
        ["--version"] => {
            println!("cuelebre-mcp {}", cuelebre_core::VERSION);
            return ExitCode::SUCCESS;
        }
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let Some(token) = std::env::var(TOKEN_ENV)
        .ok()
        .filter(|token| !token.is_empty())
    else {
        eprintln!("error: falta la clave del agente en la variable {TOKEN_ENV}");
        return ExitCode::FAILURE;
    };
    let Some(socket) = cuelebre_host::socket_path() else {
        eprintln!("error: no se sabe dónde está el socket de Cuelebre; indícalo en {SOCKET_ENV}");
        return ExitCode::FAILURE;
    };
    let server = server::Server::new(socket, token.clone());
    let result = match address {
        Some(address) => http::serve(&address, server, token).await,
        None => stdio(server).await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
