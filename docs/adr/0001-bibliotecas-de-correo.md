# 0001. Bibliotecas de IMAP, SMTP y MIME

- **Estado**: propuesta
- **Fecha**: 14 de diciembre de 2026
- **Issue**: COE-4

## Contexto

El núcleo de Cuelebre necesita hablar IMAP y SMTP y leer y escribir mensajes MIME. Mailspring lo hace con mailcore2 y libetpan, que son C y C++. Aquí se eligen sus equivalentes en Rust.

Lo que se le pide a cada pieza:

- **IMAP**: IDLE, CONDSTORE, QRESYNC, MOVE, UIDPLUS, SPECIAL-USE, autenticación XOAUTH2 y las extensiones de Gmail (`X-GM-LABELS`, `X-GM-MSGID`, `X-GM-THRID`). Gmail es un proveedor de primera clase (COE-12).
- **SMTP**: STARTTLS y TLS implícito, AUTH PLAIN, LOGIN y XOAUTH2, y envío de un mensaje ya construido.
- **MIME**: lectura tolerante con mensajes mal formados, juegos de caracteres antiguos, adjuntos y partes incrustadas; y construcción de mensajes para enviar.
- **Todas**: licencia compatible con GPL-3.0, mantenimiento activo y sin depender de bibliotecas del sistema como OpenSSL.

Las candidatas se probaron contra el servidor local de `dev/mail` (Dovecot 2.4.5) con un prototipo cada una. Los prototipos no están en el repositorio.

## Decisión

| Función | Biblioteca | Versión probada |
| --- | --- | --- |
| IMAP | `async-imap`, con Tokio | 0.12.0 |
| SMTP | `lettre`, solo el transporte | 0.11.26 |
| Lectura MIME | `mail-parser` | 1.0.5 |
| Construcción MIME | `mail-builder` | 2.0.1 |
| TLS | `rustls` | 0.23 |

El motor de sincronización no usa estas bibliotecas directamente desde todo el código: las envuelve en un módulo propio por protocolo. Así se puede cambiar una sin tocar el resto.

## Datos

Los datos de mantenimiento son de crates.io a 14 de diciembre de 2026.

### IMAP

| | `async-imap` 0.12.0 | `imap-client` 0.3.1 | `imap` 3.0.0-alpha.15 |
| --- | --- | --- | --- |
| Última versión | septiembre de 2026 | mayo de 2026 | febrero de 2025, en alfa |
| Licencia | MIT o Apache-2.0 | MIT | MIT o Apache-2.0 |
| Modelo | Asíncrono | Asíncrono | Síncrono |
| Listar carpetas con SPECIAL-USE | Sí, tipado | Sí, como texto | Sí, tipado |
| CONDSTORE (`HIGHESTMODSEQ`, `CHANGEDSINCE`) | Sí | Sí, con API propia | Sí |
| QRESYNC | Con órdenes manuales; interpreta `VANISHED` | `VANISHED` en FETCH | Interpreta `VANISHED` |
| IDLE | Sí, devuelve el aviso recibido | Sí, pero no devuelve qué ha cambiado | Sí |
| Extensiones de Gmail | Sí, interpreta las tres | No | No verificado |
| XOAUTH2 | Sí | Sí, y OAUTHBEARER | Sí |
| Resultados de FETCH | En flujo, mensaje a mensaje | Todos en memoria | Todos en memoria |
| 10.000 cabeceras (ENVELOPE) | 103 ms | 140 ms | 120 ms |
| Dependencias del prototipo | 85 | 89 | 49 |

Las tres listaron carpetas, seleccionaron INBOX y descargaron cabeceras, tamaños, fechas y estructura de los diez correos de ejemplo sin errores. Los tiempos son de una sola ejecución en local y solo sirven para descartar diferencias grandes: no las hay.

Motivos de la elección:

- **Gmail.** `async-imap` es la única que interpreta `X-GM-LABELS`, `X-GM-MSGID` y `X-GM-THRID`. En `imap-client` no hay ningún soporte y habría que añadirlo en `imap-codec`, su analizador.
- **IDLE útil.** `async-imap` devuelve la respuesta que despertó la conexión. `imap-client` solo indica que algo ha llegado.
- **Flujo.** Recibir los mensajes de uno en uno permite guardar en la base de datos mientras se descarga, sin tener un buzón entero en memoria.
- **Uso real.** La mantiene el equipo de Delta Chat, que la usa en producción contra servidores muy variados.

`imap` se descarta por ser síncrona y porque su versión 3 sigue en alfa, sin publicaciones desde febrero de 2025. `imap-client` tiene el diseño más limpio y los tipos más estrictos, pero su documentación publicada no compila (los ejemplos importan `imap_client::Client`, que no existe) y le falta Gmail.

### SMTP

| | `lettre` 0.11.26 | `mail-send` 0.7.0 |
| --- | --- | --- |
| Última versión | diciembre de 2026 | noviembre de 2026 |
| Licencia | MIT | MIT o Apache-2.0 |
| Descargas recientes | 11,4 millones | 0,2 millones |
| Enviar un mensaje ya construido | Sí (`send_raw`) | Sí |
| XOAUTH2 | Sí | Sí, y OAUTHBEARER |
| Reutilización de conexiones | Sí | No |
| Dependencias, configuración mínima con rustls | 105 | 52 |

Las dos enviaron el mensaje de prueba por el puerto 31587 con AUTH PLAIN, y las dos escaparon bien una línea que empieza por punto.

Se elige `lettre` por su base de usuarios, cincuenta veces mayor, que es la mejor garantía frente a servidores SMTP raros. Solo se usa su transporte; el mensaje lo construye `mail-builder`. `mail-send` es una alternativa válida y más ligera si `lettre` diera problemas.

### MIME

| | `mail-parser` 1.0.5 | `mailparse` 0.19.0 |
| --- | --- | --- |
| Última versión | diciembre de 2026 | noviembre de 2026 |
| Licencia | MIT o Apache-2.0 | 0BSD |
| Cuerpo de texto y HTML | Los localiza y convierte uno en otro si falta | Hay que recorrer el árbol a mano |
| Adjuntos | Los clasifica | Hay que deducirlos de las cabeceras |
| Remitente sin dirección válida | Devuelve el nombre | Error |
| 20.000 mensajes | 67 ms | 98 ms |

Las dos descodificaron bien los diez correos de ejemplo: UTF-8, ISO-8859-1, quoted-printable, base64 y nombres de fichero RFC 2231. La diferencia está en el mensaje mal formado, donde `mailparse` falla al leer el remitente, y en que `mail-parser` ya resuelve qué parte es el cuerpo y cuáles son adjuntos.

`mail-builder` es del mismo autor que `mail-parser` y no se comparó con alternativas.

## Consecuencias

- **Tokio es el entorno asíncrono del núcleo.** Lo imponen `async-imap` y `lettre` en la configuración elegida.
- **QRESYNC hay que completarlo.** `async-imap` no tiene una API para `ENABLE QRESYNC` ni para `SELECT ... (QRESYNC ...)`. Se envían como órdenes manuales. La primera versión del motor usa CONDSTORE, y QRESYNC queda como mejora.
- **`mail-parser` exige Rust 1.98.** El proyecto usa la versión estable más reciente, así que hoy no es un problema.
- **Sin bibliotecas del sistema.** Con `rustls` no hace falta OpenSSL, lo que simplifica compilar para Windows y macOS. Su motor criptográfico, `aws-lc-rs`, sí contiene C y ensamblador, y se compila dentro del binario; el motor alternativo `ring` está marcado como obsoleto en `rustls` 0.23.49.
- **Todas las licencias son compatibles con GPL-3.0.**
- **Queda sin probar** todo lo que el servidor local no cubre: Gmail real, OAuth2, servidores de Microsoft y TLS con certificados válidos. Se comprobará en COE-7, COE-12, COE-18 y COE-19.
