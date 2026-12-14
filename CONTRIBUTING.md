# Contribuir a Cuelebre

## Antes de enviar un cambio

Estas cuatro órdenes deben pasar. Son las mismas que ejecuta la CI.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
```

Las pruebas de integración necesitan además el servidor de correo local, que corre en Docker. Consulta [dev/mail/README.md](dev/mail/README.md).

```sh
cargo xtask mail reset
cargo test --workspace -- --ignored
```

## Normas

- Trabaja en una rama y abre un pull request contra `main`.
- Cada fichero de código empieza con `// SPDX-License-Identifier: GPL-3.0-only`.
- No se permite código `unsafe` en el workspace.
- Las decisiones de arquitectura se escriben como ADR en `docs/adr/`.
- Ningún secreto en el repositorio: ni claves, ni tokens, ni credenciales de cuentas de prueba.

## Código portado de Mailspring

Cuelebre es una obra derivada de Mailspring (GPL-3.0), así que se puede portar su lógica. Cuando lo hagas, indica en el pull request de qué fichero de Mailspring procede.

## Licencia

Al contribuir aceptas que tu aportación se distribuya bajo GPL-3.0.
