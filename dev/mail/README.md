# Servidor de correo de pruebas

Un servidor IMAP y SMTP local para desarrollar y probar Cuelebre sin tocar cuentas reales.
Necesita Docker.

| Pieza | Para qué sirve |
| --- | --- |
| [Dovecot](https://www.dovecot.org) 2.4 | IMAP y envío (submission). Ofrece IDLE, CONDSTORE, QRESYNC, MOVE, SPECIAL-USE y el resto de extensiones habituales. |
| [Mailpit](https://mailpit.axllent.org) | Captura todo el correo saliente. Nada sale de tu máquina. |

## Uso

```sh
cargo xtask mail up        # arranca el servidor
cargo xtask mail seed      # carga los correos de ejemplo
cargo xtask mail gen 10000 # genera un buzón grande
cargo xtask mail status    # cuántos mensajes hay en cada cuenta
cargo xtask mail reset     # borra todo, arranca y carga los ejemplos
cargo xtask mail down      # detiene el servidor y borra sus datos
```

Las pruebas de integración están desactivadas por defecto porque necesitan el servidor:

```sh
cargo xtask mail reset
cargo test --workspace -- --ignored
```

## Conexión

Cualquier dirección sirve como usuario; la cuenta se crea al iniciar sesión.
La contraseña es siempre `cuelebre`.

| Servicio | Dirección | Seguridad |
| --- | --- | --- |
| IMAP | `127.0.0.1:31143` | STARTTLS o texto claro |
| IMAP | `127.0.0.1:31993` | TLS, certificado autofirmado |
| Submission | `127.0.0.1:31587` | STARTTLS o texto claro |
| Submission | `127.0.0.1:31465` | TLS, certificado autofirmado |
| Correo saliente capturado | <http://127.0.0.1:8025> | Interfaz web y API de Mailpit |

Los puertos solo escuchan en `127.0.0.1`.

## Cuentas

| Cuenta | Contenido |
| --- | --- |
| `ana@cuelebre.test` | Los correos de `fixtures/`, tras `seed`. |
| `carga@cuelebre.test` | Los correos de `gen`, repartidos en hilos y fechados cada dos horas hacia atrás desde el 1 de diciembre de 2026. |

`gen` es determinista: el mismo número sobre un buzón vacío produce siempre los mismos correos.
Cada cuenta tiene las carpetas `Drafts`, `Sent`, `Trash`, `Junk` y `Archive` con su atributo SPECIAL-USE.

## Correos de ejemplo

| Fichero | Caso que cubre |
| --- | --- |
| `01-texto-plano` | Texto plano en ASCII |
| `02-html-alternativa` | `multipart/alternative`, UTF-8, quoted-printable, cabeceras codificadas |
| `03-adjunto` | Dos adjuntos en base64, uno con nombre de fichero RFC 2231 |
| `04` a `06-hilo` | Hilo de tres mensajes con `In-Reply-To` y `References` |
| `07-imagen-inline` | Imagen incrustada por `cid:`, imagen remota de seguimiento y `<script>` |
| `08-latin1` | ISO-8859-1 en cabeceras y cuerpo |
| `09-malformado` | Sin `Date` ni `Message-ID`, parte MIME sin cerrar, juego de caracteres desconocido |
| `10-lista` | Boletín con `List-Id` y `List-Unsubscribe` |

Para añadir un caso, crea otro `.eml` en `fixtures/`. Se cargan por orden alfabético.

## Lo que este servidor no cubre

- **Gmail.** Las etiquetas (`X-GM-LABELS`), `All Mail` y OAuth solo se pueden probar contra Gmail.
- **Entrega entre cuentas.** El correo enviado se queda en Mailpit y no llega al buzón del destinatario. Para simular correo entrante, añádelo por IMAP con `APPEND`.
