# Buscar en el correo

La caja de búsqueda admite texto libre y filtros. Todo lo que escribas tiene que
cumplirse a la vez, salvo que digas otra cosa.

| Escribes | Encuentra |
| --- | --- |
| `factura marzo` | mensajes con las dos palabras, en cualquier parte |
| `"visto bueno"` | esa frase exacta |
| `de:bea` · `from:bea` | lo que envía Bea (nombre o dirección) |
| `para:gorka` · `to:` · `cc:` | lo que va dirigido a Gorka |
| `asunto:presupuesto` · `subject:` | solo en el asunto |
| `es:noleido` · `is:unread` | sin leer (`es:leido`, `es:destacado`, `es:respondido`, `es:borrador`) |
| `tiene:adjunto` · `has:attachment` | con ficheros adjuntos |
| `desde:2026-01-31` · `since:` · `after:` | de ese día en adelante |
| `antes:2026-02` · `before:` | anteriores a esa fecha |
| `en:papelera` · `in:trash` | en una carpeta: `entrada`, `enviados`, `borradores`, `archivo`, `spam`, `papelera`, el nombre de una tuya o `todo` |
| `-boletín` · `NO boletín` | lo que no lo contiene |
| `factura O recibo` · `OR` | cualquiera de las dos |
| `(factura O recibo) de:gorka` | los paréntesis agrupan |

Las fechas pueden ser `2026-01-31`, `31/1/2026`, `2026-01`, `2026`, `hoy`, `ayer`
o un tiempo atrás: `7d`, `2s` (semanas), `3m`, `1a`.

`O`, `Y` y `NO` (o `OR`, `AND`, `NOT`) solo cuentan como operadores en mayúsculas.

No hace falta acertar con tildes, mayúsculas ni plurales: `reunion` encuentra
«Reunión» y `facturas`, «factura». Se busca por el principio de cada palabra,
así que `presu` encuentra «presupuesto».

La papelera y el correo no deseado solo aparecen si los pides con `en:`.

## En este equipo y en el servidor

Primero se busca en lo que ya está guardado, que es inmediato. A la vez se
pregunta al servidor de cada cuenta por lo que aún no se ha descargado; lo que
encuentra se guarda y aparece en la lista. Como mucho se traen los 50 mensajes
más recientes de cada carpeta por búsqueda.

En Gmail se usa su propia búsqueda. En el resto de servidores, la de IMAP, que
no sabe buscar por adjuntos y trata las tildes a su manera: por eso lo que
devuelve se vuelve a filtrar aquí.
