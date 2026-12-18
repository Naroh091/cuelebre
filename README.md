# Cuelebre

Cliente de correo de escritorio, rápido y local, con IA opcional y control por agentes.

> Estado: en fase inicial. Todavía no hay nada utilizable.

## Objetivos

- **Núcleo nativo en Rust**: sincronización, base de datos y búsqueda.
- **IA con tus propias claves (BYOK)**: Anthropic, cualquier endpoint compatible con OpenAI o modelos locales. Sin intermediarios.
- **Búsqueda semántica** con vectores, además de la búsqueda de texto completo.
- **Control por agentes**: CLI, servidor MCP y ACP, con permisos y registro de auditoría.
- **Interfaz rediseñada**, sobre Tauri 2.
- **Sin servicios de pago ni cuenta obligatoria**: todo funciona en local o es autoalojable.

## Estructura

| Crate | Contenido |
|---|---|
| `crates/cuelebre-core` | Modelo de datos, lectura MIME, almacén SQLite con hilos y búsqueda, y cola de tareas |
| `crates/cuelebre-sync` | Conexión IMAP, sincronización, vigilancia con IDLE, envío por SMTP, inicio de sesión OAuth y cuentas |
| `crates/cuelebre-cli` | CLI `cuelebre` |
| `crates/cuelebre-mcp` | Servidor MCP |
| `crates/cuelebre-testkit` | Utilidades para pruebas contra el servidor de correo local |
| `xtask` | Tareas de desarrollo (`cargo xtask mail ...`) |

La aplicación de escritorio (Tauri 2 y Svelte 5) está en `apps/desktop`, fuera del espacio de trabajo de Cargo; su [README](apps/desktop/README.md) explica cómo arrancarla. Las decisiones de arquitectura se documentan en `docs/adr/`. Las Views (mini-aplicaciones sobre el correo) y su API están en [docs/views.md](docs/views.md).

## Desarrollo

Requiere Rust estable, instalado con [rustup](https://rustup.rs).

```sh
cargo build --workspace
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

Para probar el núcleo contra el servidor de correo local (necesita Docker, ver [dev/mail/README.md](dev/mail/README.md)):

```sh
cargo xtask mail reset
export CUELEBRE_PASSWORD=cuelebre
cargo run -p cuelebre-cli -- sync prueba.db ana@cuelebre.test 127.0.0.1 31993 tls --accept-invalid-certs
cargo run -p cuelebre-cli -- search prueba.db ana@cuelebre.test presentación
cargo run -p cuelebre-cli -- threads prueba.db ana@cuelebre.test
cargo run -p cuelebre-cli -- watch prueba.db ana@cuelebre.test 127.0.0.1 31993 tls --accept-invalid-certs
```

Para probarlo con una cuenta real de Gmail, sigue [docs/gmail-oauth.md](docs/gmail-oauth.md):

```sh
cargo run -p cuelebre-cli -- login gmail correo.db
cargo run -p cuelebre-cli -- sync correo.db tu.cuenta@gmail.com
```

Consulta [CONTRIBUTING.md](CONTRIBUTING.md) antes de enviar cambios.

## Origen y licencia

Cuelebre es una obra derivada de [Mailspring](https://github.com/Foundry376/Mailspring) y de [Mailspring-Sync](https://github.com/Foundry376/Mailspring-Sync), de Foundry 376, LLC y sus colaboradores, ambos bajo GPL-3.0. Reimplementa su diseño en Rust y puede incluir código portado de esos proyectos.

Cuelebre es un proyecto independiente. No está afiliado a Mailspring ni a Foundry 376, ni cuenta con su respaldo.

Se distribuye bajo la licencia [GPL-3.0](LICENSE).
