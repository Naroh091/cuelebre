# Views

Una View es una mini-aplicación sobre tu correo que vive dentro de Cuelebre: un resumen, un tablero, un panel junto a la conversación abierta. Se abre desde la pestaña «Views».

Puedes usar una plantilla, pedírsela al constructor con tus palabras, escribirla a mano o instalar una que te hayan pasado como fichero. Por qué está hecho así y qué límites tiene lo cuenta el [ADR 0006](adr/0006-views.md).

## Qué puede hacer y qué no

Una View se ejecuta en este equipo, en un marco aislado: no ve la ventana de Cuelebre, no tiene red y no puede enviar ni borrar correo. Solo habla con el correo por la API de abajo.

| Lo que hace | Necesita |
| --- | --- |
| Ver tus cuentas, carpetas y la lista de conversaciones (quién, cuándo, asunto), buscar, contar, sugerir contactos, guardar sus propios datos | Nada |
| Leer el texto de los mensajes y sus adjuntos | `bodies` |
| Archivar, mover, marcar y dejar borradores | `modify` |
| Pasar texto a tu modelo de IA | `ai` |
| Que ese modelo sea de fuera de este equipo | `ai-remote` |

Los permisos los concedes tú, uno a uno, y los cambias cuando quieras. Una View recién instalada no tiene ninguno. Con `ai`, además, solo lee el correo de las cuentas que has permitido a la IA en Preferencias › IA.

Lo que hace cada View queda en el registro de Preferencias › Agentes.

## El constructor

En el editor, cuenta qué quieres y el constructor escribe la View y la prueba con datos de ejemplo. Usa el modelo «capaz» de Preferencias › IA, que tiene que saber usar herramientas.

- **No ve tu correo.** Recibe tu petición, la View que haya en el editor y, de cada prueba, si se ha pintado bien o un error corto.
- Cada sesión tiene un tope de gasto que eliges tú. Si el servicio no tiene precios puestos, no se puede calcular.
- «Deshacer el último cambio» vuelve a la versión anterior de la sesión. Las versiones guardadas (hasta 30) están en «Versiones».
- La muestra usa datos de ejemplo: diez correos inventados y un modelo que siempre responde lo mismo. Una View que filtra o analiza puede salir vacía ahí. En una View ya guardada puedes cambiar la muestra a «tu correo»: usa los permisos que le has dado y lo que guarde se queda guardado. Al constructor no le llega nada de eso; él prueba siempre con los datos de ejemplo.
- Lo que le pides y lo que responde se guarda con la View, y lo ves al volver a editarla. El constructor no lo recuerda: en cada sesión parte de la View como está.

Una View de página sigue funcionando aunque salgas de ella, mientras el programa esté abierto (se mantienen las tres últimas que hayas abierto). Si cierras el programa, solo queda lo que la View haya guardado en su almacén.

## Escribir una a mano

Una View es un documento HTML con su `<style>` y su `<script>`:

```html
<h1>Sin leer</h1>
<p id="n" class="muted">Cargando…</p>
<script>
  cuelebre.search({ query: 'is:unread', limit: 50 }).then((found) => {
    document.getElementById('n').textContent = found.length + ' conversaciones';
    cuelebre.badge(found.length || '');
  });
</script>
```

Reglas:

- Sin nada de fuera: ni `<script src>`, ni hojas de estilo, ni imágenes o letras remotas. Imágenes, solo incrustadas (`data:`).
- Los atributos `onclick`, `onchange`… no funcionan. Usa `addEventListener`.
- Al pintar texto del correo usa `textContent`, no `innerHTML`: lo que dicen los mensajes lo ha escrito otra persona.
- Hasta 512 KB.

### Aspecto

Ya hay una hoja de estilo con la tipografía de la aplicación y estilos para `button` (y `button.primary`), `input`, `select`, `table`, y las clases `.card`, `.row`, `.pill`, `.muted` y `.bad`.

Para los colores usa las variables del tema, que cambian solas entre claro y oscuro: `--bg1` `--bg2` `--bg3` (fondos), `--ink` `--ink2` `--mut` (texto), `--line` `--line2` (bordes), `--acc` (acento), `--bad`, `--ok`, `--r1` `--r2` (radios).

## La API (versión 1)

Todo está en el objeto `cuelebre` y devuelve promesas. Un fallo rechaza con un `Error` cuyo `message` se puede enseñar tal cual, y con `code` (`denied`, `invalid`, `not_found`…).

### Contexto y avisos

| | |
| --- | --- |
| `cuelebre.ready` | Promesa con `{ placement, theme, thread, mock }`. En un panel, `thread` es la conversación abierta o `null`. `mock` es `true` en la muestra del editor. |
| `cuelebre.on('thread', fn)` | La conversación abierta ha cambiado (paneles). |
| `cuelebre.on('changed', fn)` | Ha llegado o cambiado correo. |
| `cuelebre.on('theme', fn)` | Ha cambiado el tema. Los colores se actualizan solos. |

### Leer

| Llamada | Devuelve |
| --- | --- |
| `accounts()` | `[{ account, email, name }]` |
| `folders({ account })` | `[{ folder, path, role, total, unread }]`. `role`: `inbox`, `sent`, `drafts`, `archive`, `trash`, `junk`, `all`, `flagged`, `important` o `null`. |
| `threads({ account, folder?, limit?, offset? })` | `[{ thread, account, subject, from, date, messages, unread, snippet }]`. `from` es una lista de `"Nombre <correo>"`; `date`, `"AAAA-MM-DD HH:MM"`. |
| `search({ query, account?, limit? })` | Igual, con `excerpt`. La consulta admite lo mismo que el buscador: `from:`, `to:`, `subject:`, `in:`, `is:unread`, `is:flagged`, `has:attachment`, `after:`, `before:`. |
| `counts({ account, by, folder?, since?, limit? })` | `by: "sender"` o `"day"`. `[{ key, total, unread, last, name? }]`; `since` y `last`, en segundos Unix. |
| `contacts({ query, limit? })` | `[{ name, email }]` |
| `thread({ thread, full? })` · `bodies` | `{ thread, subject, messages: [{ message, from, to, cc, date, unread, flagged, text, attachments }] }` |
| `attachment({ message, index })` · `bodies` | El texto de un adjunto. |

Sin `bodies`, `threads` y `search` no traen `snippet` ni `excerpt`.

### Cambiar · `modify`

| Llamada | |
| --- | --- |
| `archive({ thread })` | |
| `move({ thread, folder })` | |
| `mark({ thread, read?, flagged? })` | |
| `draft({ account, to?, subject?, text, reply_to? })` | Lo deja en borradores. No envía. |

### Lo propio de la View

| Llamada | |
| --- | --- |
| `data.get(key)`, `data.set(key, value)`, `data.delete(key)`, `data.keys()` | Almacén privado: hasta 500 claves de 64 KB. Se borra con la View. |
| `badge(text)` | Marca corta junto al nombre de la View. Vacío la quita. |
| `ai.generate({ prompt, system?, maxTokens?, schema? })` · `ai` | Texto del modelo «rápido». El gasto va a tu cuenta. |

### Llevar al usuario a otro sitio

No tocan el correo y no piden permiso:

| Llamada | |
| --- | --- |
| `open.thread(thread)` | Abre esa conversación. |
| `open.search(query)` | Abre el buscador con esa consulta. |
| `open.compose({ to?, cc?, subject?, text? })` | Abre el redactor con eso puesto. No envía. |

## Compartir

«Guardar como fichero» deja un `.cuelebre-view.json` en Descargas con el manifiesto y el código. No lleva tus datos ni tus permisos.

Quien lo instale verá qué pide antes de concederle nada. **Una View de un fichero es código de otra persona**: dale solo lo que necesite para lo que esperas de ella.

## Lo que falta

- Acceso a la red (el permiso `network` aún no se puede conceder).
- Parar una View cuyo código no termina: hoy se avisa, pero puede dejar la ventana sin responder.
- Plantillas de envíos, recibos y personas; y los textos en inglés.
