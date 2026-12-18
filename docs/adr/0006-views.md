# 0006. Views: un documento HTML en un marco aislado

- **Estado**: propuesta
- **Fecha**: 18 de diciembre de 2026
- **Issues**: COE-67 a COE-72

## Contexto

Una View es una mini-aplicación sobre el correo del usuario: un tablero, un resumen, un panel junto a la conversación. La escribe el usuario, el constructor (el modelo de IA del propio usuario) o un tercero que la comparte como fichero. En los tres casos es **código que Cuelebre no ha escrito** y que se ejecuta junto al correo, así que hay que decidir tres cosas: en qué formato se escribe, dónde se ejecuta y qué puede tocar.

Lo que complica la segunda es cómo decide Tauri quién puede llamar a las órdenes de la aplicación. Leyendo su código (2.13):

- Una orden solo se atiende si llega con la clave de invocación, que se inyecta en la página principal.
- Además se comprueba el origen del marco que llama: las órdenes de la aplicación solo se atienden desde orígenes locales.
- Un esquema de URL propio (`cuelebre-view://…`) **cuenta como local** fuera de Windows. Servir las Views por un esquema propio las dejaría a una sola barrera, la clave, de todas las órdenes.
- En WKWebView, el canal de órdenes es alcanzable desde cualquier marco.

## Decisión

### Formato

Una View es **un único documento HTML** (marcado, `<style>` y `<script>`), de hasta 512 KB, con un manifiesto aparte: nombre, descripción, dónde se ve (`page` o `panel`), permisos que pide y versión de la API. Sin dependencias ni paso de compilación: lo que se guarda es lo que se ejecuta, y cabe en un fichero `.cuelebre-view.json` para llevarlo a otro equipo.

No hay compatibilidad con los complementos de Mailspring (JSX sobre sus componentes internos): atan a un árbol de React y a una API interna que Cuelebre no tiene.

### Aislamiento

Cada View va en un `<iframe sandbox="allow-scripts" srcdoc="…">`:

- **Sin origen.** Sin `allow-same-origin` el marco tiene un origen opaco: no puede leer la página de la aplicación, ni su almacenamiento, ni sus cookies.
- **Sin órdenes de la aplicación.** La dirección del marco es `about:srcdoc`, que para Tauri no es local, y el marco no tiene la clave de invocación. Son dos barreras independientes.
- **Sin red.** El marco hereda la política de contenido de la aplicación y añade la suya: `default-src 'none'`, sin conexiones, sin formularios, sin marcos ni trabajadores; imágenes y letras solo incrustadas (`data:`, `blob:`). El guion de arranque quita además `WebSocket`, `EventSource`, `WebTransport` y WebRTC.
- **Sin ventanas ni navegación de la ventana principal**, que el `sandbox` no concede.
- La aplicación **no arranca dentro de un marco**: si una View se navega a sí misma hasta la dirección de la aplicación, se queda en blanco.

La única salida es `postMessage` hacia la página, que atiende un puente (`ViewFrame.svelte`). El puente solo escucha a su propio marco, y es él, no la View, quien dice de qué View se trata. Cada llamada va al núcleo con ese número y allí se comprueba contra lo concedido.

### El coste: la política de contenido de la aplicación

Un `srcdoc` hereda la política de quien lo crea, y la de Cuelebre era `default-src 'self'`: ningún guion escrito dentro del marco se ejecutaría. Para que las Views funcionen, `script-src` pasa a ser:

```
script-src 'self' 'sha256-<huella de runtime.js>' 'unsafe-eval'
```

- La huella deja ejecutar **un** guion en línea: el de arranque (`apps/desktop/src/views/runtime.js`), que es código de Cuelebre. Una prueba falla si el fichero cambia y la huella no.
- El código de la View no entra como `<script>`: la página lo separa del marcado (en un documento inerte), se lo manda al marco por `postMessage` y el arranque lo ejecuta con `new Function`. De ahí `'unsafe-eval'`.

`'unsafe-eval'` vale también para la página principal, y eso es una defensa menos: si un fallo de la interfaz dejase a un atacante llamar a `eval` con texto suyo, antes la política lo paraba y ahora no. Lo que no cambia: sigue sin poder cargarse un guion de fuera ni ejecutarse uno en línea, el HTML de los correos sigue en su propio marco sin `allow-scripts`, y la interfaz no usa `eval` ni `{@html}` con contenido del correo.

La alternativa sin `'unsafe-eval'` es servir cada View desde un origen aparte de verdad, con su propia política (un servidor local en un puerto, o un esquema que Tauri no trate como local). Es más pieza y abre un puerto; queda como mejora si esta relajación no convence.

### Qué puede tocar

Una API propia y pequeña (`window.cuelebre`, [referencia](../views.md)), no las herramientas de los agentes tal cual:

- **Siempre**: cuentas, carpetas, lista de conversaciones y búsqueda **sin texto** (quién, cuándo, asunto), recuentos, contactos, un almacén privado y una marca junto al nombre.
- **Con permiso**, uno a uno y concedidos por el usuario: leer cuerpos y adjuntos (`bodies`), archivar, mover, marcar y dejar borradores (`modify`), usar el modelo de IA (`ai`), y que ese modelo sea de fuera del equipo (`ai-remote`, que se pregunta aparte).
- **Nunca**: enviar, borrar, ni llegar a la red.

Una View nueva, venga de donde venga, empieza sin nada concedido. Cada una es un cliente más en el registro de Preferencias › Agentes, y borrarla revoca su acceso.

El constructor escribe la View con una sola herramienta y la prueba con **datos de ejemplo**: del pintado solo le vuelve si ha ido bien o un error corto. No ve correo del usuario.

## Consecuencias

- **El permiso `network` existe en el manifiesto pero no se puede conceder.** Con este aislamiento el marco no tiene red. Hacerlo bien pide un intermediario en Rust que limite los servidores y guarde las credenciales en el llavero; queda para más adelante.
- **Un bucle sin fin puede colgar la ventana.** En WKWebView el marco comparte hilo con la página. El puente detecta que la View no responde y lo dice, pero no puede interrumpirla. La salida real es ejecutar el código en un trabajador o en otro proceso.
- **Los manejadores escritos en el marcado (`onclick="…"`) no funcionan**: hay que usar `addEventListener`. El constructor lo sabe.
- **WebRTC** no lo cubre la política de contenido en todos los motores. Se quita del marco al arrancar y se pide `webrtc 'block'`, pero es la barrera menos firme de todas.
- La prueba con una View hostil está hecha en Chromium con la política de producción. **Falta repetirla en la aplicación real** (WKWebView en macOS, WebView2 en Windows, WebKitGTK en Linux), que es donde vale.
- La API tiene versión (`api: 1`). Cambiarla sin romper Views ya escritas es añadir, no quitar.
