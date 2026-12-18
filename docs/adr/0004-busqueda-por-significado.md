# 0004. Búsqueda por significado: dónde viven los vectores y quién los calcula

- **Estado**: propuesta
- **Fecha**: 18 de diciembre de 2026
- **Issue**: COE-36

## Contexto

La búsqueda por palabras (FTS5) no encuentra «la factura del hosting» si el correo dice «recibo del alojamiento». Para eso hacen falta vectores: de cada trozo de correo se guarda uno, y buscar es comparar el de la consulta con los guardados.

Hay que decidir dos cosas: dónde se guardan y comparan, y quién los calcula.

Lo que condiciona:

- El workspace prohíbe `unsafe` (`unsafe_code = "forbid"`).
- Todo lo del usuario vive en una sola base de datos SQLite, que el anfitrión abre en exclusiva (ADR 0002).
- Cuelebre no tiene servidores. Nada sale del equipo sin que el usuario lo decida.
- El instalador debe seguir siendo pequeño.

## Opciones

### Almacén

| Opción | A favor | En contra |
| --- | --- | --- |
| Columna BLOB en SQLite y comparación exhaustiva | Sin dependencias; misma base de datos y mismas transacciones; los filtros son SQL normal | El tiempo crece con el buzón |
| `sqlite-vec` | Misma base de datos; consultas en SQL | Es una extensión en C: cargarla exige `unsafe`. Hoy también compara exhaustivamente |
| LanceDB | Índices aproximados; pensado para esto | Segundo almacén con su formato y sus ficheros; borrar un mensaje deja de ser una transacción; dependencia grande |
| Índice HNSW propio (`usearch`, `hnsw_rs`) | Muy rápido | Otro fichero que mantener en sincronía; los filtros hay que aplicarlos después, y con filtros estrechos se pierde lo encontrado |

### Quién calcula

| Opción | A favor | En contra |
| --- | --- | --- |
| Un servicio compatible con OpenAI (`/embeddings`), que incluye Ollama en el propio equipo | Ya está hecho en `cuelebre-ai`; con Ollama nada sale del equipo; el usuario elige modelo | Hay que tener Ollama o una clave |
| Modelo incluido (`fastembed` u ONNX Runtime) | Funciona sin configurar nada | Suma decenas o cientos de megas entre biblioteca y modelo; ONNX Runtime es código nativo con su propia matriz de plataformas |

## Decisión

**Vectores en SQLite, en una columna BLOB, comparados uno a uno en Rust.** Tabla `passage`, por cuenta y por `stable_id` del mensaje, con el nombre del modelo en cada fila.

**Los calcula el servicio que el usuario elija**, por la interfaz `/embeddings`. La opción que se recomienda en la interfaz es Ollama, porque el texto no sale del equipo. Incluir un modelo propio queda aplazado, no descartado.

Los resultados se funden con los de FTS5 con RRF (k = 60). Los filtros de la consulta (`de:`, `en:`, fechas…) se aplican a las dos listas con el mismo SQL.

### Datos

Medido con `big_indexes_are_searched` (vectores de 768 números, base de datos en memoria, compilación optimizada, un Mac con Apple Silicon):

| Pasajes | Una consulta |
| --- | --- |
| 10 000 | 11 ms |
| 100 000 | 117 ms |

Un mensaje da de media poco más de un pasaje, así que 100 000 pasajes es un buzón de decenas de miles de mensajes. En disco, cada pasaje de 768 números ocupa 3 KB más su texto: unos 400 MB para 100 000.

Lo que **no** está medido: la primera consulta con la base de datos en disco y sin caché, que leerá esos megas; el tiempo de indexado, que depende del servicio elegido; y la calidad en español e inglés, que depende del modelo. Para esto último hay un conjunto de consultas en `crates/cuelebre-ai/tests/eval.rs`, que se pasa contra el modelo que se quiera probar.

## Consecuencias

- No hay dependencias nuevas ni `unsafe`. Borrar un mensaje y sus vectores es una sola base de datos.
- Cambiar de modelo es reindexar: los vectores de otro modelo se borran y los mensajes vuelven a la cola. Los de distinto tamaño se ignoran al comparar.
- La búsqueda por significado no funciona recién instalado: hay que elegir un modelo. Mientras no se haga, la búsqueda es la de siempre.
- Con un servicio en la nube, indexar envía el texto de toda la cuenta. Por eso se activa cuenta a cuenta, con ese aviso, y respeta las exclusiones de remitentes y carpetas.
- El coste por consulta crece en línea recta con el buzón. Pasado el medio millón de pasajes habrá que guardar los vectores en memoria entre consultas, reducirlos (cuantizar a 8 bits) o pasar a un índice aproximado. La tabla no cambia en ninguno de los tres casos.
- El texto de los adjuntos (PDF, documentos) no se indexa todavía.

## Se revisa si

- Las consultas pasan de 300 ms en buzones reales.
- Aparece una forma de cargar `sqlite-vec` sin `unsafe`, o se acepta una excepción acotada.
- Se decide incluir un modelo para que funcione sin configurar.
