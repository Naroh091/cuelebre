# Agentes: línea de órdenes y servidor MCP

Cuelebre deja que otros programas lean y ordenen el correo: un agente como Claude Code o Hermes por el servidor MCP, o cualquier script por la orden `cuelebre`. Los dos caminos llegan al mismo sitio y con las mismas reglas.

## Cómo funciona

Solo un proceso abre la base de datos: el **anfitrión** ([ADR 0002](adr/0002-arquitectura-de-procesos.md)). Es la aplicación mientras está abierta, o `cuelebre daemon` si no. `cuelebre` y `cuelebre-mcp` son clientes suyos: se conectan a un socket local, se presentan con una clave y piden herramientas.

```text
Claude Code ── stdio ──▶ cuelebre-mcp ─┐
script ───────────────▶ cuelebre ──────┼─ socket ─▶ anfitrión ─▶ base de datos
Hermes ─── HTTP local ─▶ cuelebre-mcp ─┘          (permisos, registro)
```

Los permisos se comprueban en el anfitrión, en cada llamada. No hay nada que un cliente pueda saltarse por hablar el protocolo a mano.

## Claves y permisos

En **Preferencias › Agentes** se da acceso a cada programa. Al crearlo se elige:

| Nivel | Puede |
| --- | --- |
| Solo leer | Buscar y leer |
| Leer y dejar borradores | Además, escribir borradores |
| Leer, redactar y ordenar | Además, archivar, mover y marcar |
| Todo, y pedir envíos y borrados | Además, pedir que se envíe un borrador o se tire una conversación |

Y en qué cuentas. La clave (`cue_…`) se enseña una vez; en la base de datos solo queda su huella. Quitar el acceso la invalida al momento, también en las conexiones abiertas.

**Enviar y tirar a la papelera nunca se hacen solos.** La petición queda pendiente y aparece en la aplicación, con el texto del mensaje, para aprobarla o rechazarla. El agente recibe «pendiente», no «hecho».

Todo lo que hace cada agente queda en el registro de esa misma pantalla, lo consiga o no, durante 90 días. Hay un tope de 120 peticiones por minuto, 30 de ellas de cambios, y de 10 peticiones esperando confirmación.

El contenido de los correos es de terceros. El servidor MCP se lo advierte al modelo en sus instrucciones, pero esa advertencia no es una defensa: lo que protege es que nada irreversible sale sin tu confirmación. Las amenazas y sus límites están en [ia-seguridad.md](ia-seguridad.md).

## Instalar los programas

Todavía no van dentro del instalador. Desde el repositorio:

```sh
cargo install --path crates/cuelebre-cli   # instala `cuelebre`
cargo install --path crates/cuelebre-mcp   # instala `cuelebre-mcp`
```

Los dos leen la clave de la variable `CUELEBRE_TOKEN`. El socket está junto a la base de datos; si no es el habitual, se indica en `CUELEBRE_SOCKET`. La ruta sale al pie de Preferencias › Agentes.

## Servidor MCP

### Claude Code

```sh
claude mcp add cuelebre --env CUELEBRE_TOKEN=cue_… -- cuelebre-mcp
```

### Claude Desktop

En `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "cuelebre": {
      "command": "cuelebre-mcp",
      "env": { "CUELEBRE_TOKEN": "cue_…" }
    }
  }
}
```

### Hermes Agent y otros

Cualquier cliente de MCP sirve con una de estas dos formas:

- **stdio**: ejecutar `cuelebre-mcp` con `CUELEBRE_TOKEN` en su entorno. Es la misma configuración que la de Claude Desktop, con el nombre de campos que use cada agente.
- **HTTP en este equipo**: arrancar `cuelebre-mcp --http` (escucha en `127.0.0.1:8765`; admite otra dirección local) y dar al agente la dirección `http://127.0.0.1:8765/mcp` con la cabecera `Authorization: Bearer cue_…`.

La configuración concreta de Hermes no está comprobada contra su documentación.

El servidor HTTP solo escucha en el propio equipo, exige la clave en cada petición y rechaza las que vienen de una página web. Responde a cada POST con JSON; no abre flujos del servidor al cliente.

### Qué ofrece

Herramientas, según el nivel de la clave: `list_accounts`, `list_folders`, `search`, `list_threads`, `read_thread`, `read_attachment`, `create_draft`, `archive`, `move`, `mark`, `send_draft`, `trash`.

Recursos: `cuelebre://account/{cuenta}/folder/{carpeta}`, `cuelebre://thread/{hilo}` y `cuelebre://thread/{hilo}/message/{mensaje}`.

## Línea de órdenes

```sh
export CUELEBRE_TOKEN=cue_…
cuelebre accounts
cuelebre search "factura de:gorka" --limit 5
cuelebre read 128
echo "El jueves los tienes." | cuelebre draft ana --to bea@cuelebre.test --reply-to 40
cuelebre archive 128
```

`cuelebre` sin argumentos enseña todas las órdenes. `cuelebre call <herramienta> '<json>'` usa cualquier herramienta con sus argumentos tal cual.

### Salida con `--json`

Todas las órdenes admiten `--json`. La salida es una línea con una de estas tres formas, y no cambia entre versiones:

```json
{"ok":true,"result":…}
{"ok":true,"pending":{"approval":4,"summary":"Enviar a bea@cuelebre.test: «Hola»"}}
{"ok":false,"error":{"code":"denied","message":"…"}}
```

`result` es lo que devuelve la herramienta. `pending` significa que la petición espera al usuario. Con `--json` el fallo también va por la salida estándar.

| Código de salida | Significa |
| --- | --- |
| 0 | Hecho, o pendiente de confirmación |
| 1 | No se ha podido; el motivo está en `error.code` |
| 2 | La orden está mal escrita (`usage`) |

Valores de `error.code`: `unauthorized` (clave desconocida o revocada), `denied` (el nivel o el alcance no lo permiten), `invalid` (argumentos), `not_found`, `busy` (demasiadas peticiones), `unavailable`, `internal`, `no_host` (Cuelebre no está abierto), `closed`, `usage`.

Lo que devuelve cada herramienta:

| Herramienta | `result` |
| --- | --- |
| `list_accounts` | Lista de `{account, email, name}` |
| `list_folders` | Lista de `{folder, path, role, total, unread}` |
| `search`, `list_threads` | Lista de `{thread, account, subject, from, date, messages, unread, snippet}`; `search` añade `excerpt` |
| `read_thread` | `{thread, subject, messages}`; cada mensaje, `{message, folder, from, to, cc, date, unread, flagged, text, cut, attachments}` |
| `read_attachment` | El texto del adjunto |
| `create_draft` | `{draft, note}` |

## Con la aplicación cerrada

```sh
cuelebre daemon ~/Library/Application\ Support/app.cuelebre.desktop/cuelebre.db
```

Atiende el socket y mantiene sincronizadas las cuentas guardadas. Sirve para leer, buscar, dejar borradores y ordenar. No sirve para lo que necesita la aplicación:

- Las peticiones de envío y borrado se quedan pendientes hasta que se aprueban en ella.
- Los adjuntos solo se leen con ella abierta.
- Las cuentas de Google necesitan `CUELEBRE_GOOGLE_CLIENT_ID` y `CUELEBRE_GOOGLE_CLIENT_SECRET` en el entorno ([gmail-oauth.md](gmail-oauth.md)).

Si el demonio ya atiende el socket cuando se abre la aplicación, sigue atendiendo él. Conviene pararlo antes de abrirla.

## Lo que falta

- Windows: no hay socket local todavía.
- Etiquetas: el núcleo aún no las tiene.
- La búsqueda de los agentes es por palabras; la búsqueda por significado solo está en la aplicación.
- Estado de la sincronización y alta de cuentas por el socket. Las cuentas se añaden en la aplicación o con `cuelebre login`.
- No se usa el SDK `rmcp`: el servidor implementa a mano la parte del protocolo que necesita (herramientas y recursos, sin flujos ni avisos del servidor).
