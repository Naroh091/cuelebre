# Cuelebre: aplicación de escritorio

Ventana de Tauri 2 con una interfaz en Svelte 5. El backend (`src-tauri`) usa
los mismos módulos que la línea de órdenes: `cuelebre-core` y `cuelebre-sync`.

## Arrancar en desarrollo

Hace falta Rust, Node 22 y, en Linux, las bibliotecas de WebKitGTK 4.1.

```sh
cd apps/desktop
npm ci
npx tauri dev
```

Variables de entorno:

- `CUELEBRE_DB`: ruta de la base de datos. Sin ella se usa `cuelebre.db` en la
  carpeta de datos de la aplicación.
- `CUELEBRE_GOOGLE_CLIENT_ID` y `CUELEBRE_GOOGLE_CLIENT_SECRET`: datos de la
  aplicación OAuth de Google, necesarios para «Añadir cuenta de Gmail».
  Cómo conseguirlos: [docs/gmail-oauth.md](../../docs/gmail-oauth.md).

Las cuentas que no son de Gmail se añaden con su contraseña desde «Añadir otra
cuenta de correo». Para proponer los servidores se consulta el dominio (nunca la
dirección) en la base pública de Thunderbird; la contraseña va al llavero del
sistema y la cuenta solo se guarda si se puede entrar en los dos servidores.

La aplicación y `cuelebre` (la línea de órdenes) pueden compartir base de
datos: una cuenta añadida con `cuelebre login` aparece en la aplicación.

`npm run dev` a solas abre la interfaz en un navegador con datos de ejemplo,
sin backend.

La caja de búsqueda admite filtros como `de:bea es:noleido`:
[docs/busqueda.md](../../docs/busqueda.md).

## Instalar una copia

Los avisos de correo nuevo, el arranque con el equipo y los enlaces `mailto:`
dependen de que el sistema conozca la aplicación, así que en `tauri dev` no
funcionan. Para probarlos hace falta empaquetarla:

```sh
npx tauri build
```

El resultado queda en `src-tauri/target/release/bundle`. Los datos de Google que
haya en las variables de entorno al compilar se quedan dentro de esa copia: no
la compartas si son los tuyos.

Al cerrar la ventana en macOS, la aplicación sigue en marcha. Se sale con ⌘Q o
desde el icono de la barra de menús.

## Comprobaciones

```sh
npm run check && npm run build
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

## Qué hace hoy

Leer el correo de las cuentas guardadas, buscar, marcar como leído o
destacado, archivar, mover y enviar a la papelera, con sincronización en
segundo plano. También redactar, responder y reenviar con
formato, imágenes dentro del texto, firma por cuenta, adjuntos (25 MB en total)
y sugerencias de personas con las que ya hay correo.

Lo que se escribe se guarda solo: en el equipo tras cada pausa, y en la carpeta
de borradores del servidor al cerrar el redactor o tras un rato sin escribir.
Al enviar, el mensaje espera unos segundos por si se quiere deshacer; si se
cierra el programa mientras tanto, sale antes de cerrar.

Los fallos de la interfaz salen por la terminal con el prefijo `[interfaz]`.

El HTML de un correo no es de fiar: se pinta en un marco aislado, sin scripts
y sin acceso a la red salvo que el usuario pida cargar las imágenes. Los
enlaces se abren en el navegador del sistema. En el redactor, el mensaje citado
va en el mismo tipo de marco y del resto solo queda lo que admite el esquema
del editor (`src/lib/richtext.ts`).
