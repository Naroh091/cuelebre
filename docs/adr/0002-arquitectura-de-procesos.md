# 0002. Arquitectura de procesos y API del núcleo

- **Estado**: propuesta
- **Fecha**: 14 de diciembre de 2026
- **Issue**: COE-3

## Contexto

Cuelebre tiene cuatro formas de usarse: la aplicación de escritorio, la línea de órdenes, el servidor MCP y, más adelante, las Views. Todas necesitan lo mismo: leer el correo guardado, lanzar acciones y enterarse de los cambios.

Mailspring lo resuelve con un proceso `mailsync` en C++ por cuenta. Solo ese proceso escribe en la base de datos; la interfaz la abre en modo lectura y le envía tareas en JSON por la entrada estándar. De ese diseño interesa conservar dos ideas: **un único escritor** y **tareas con una fase local inmediata y otra remota**.

Restricciones propias:

- Los agentes deben poder usar Cuelebre con la ventana cerrada.
- Los permisos y la auditoría de agentes (COE-47) no pueden depender de que cada cliente los aplique bien.
- No hay servidor propio: todo corre en la máquina del usuario.

## Opciones

### A. El núcleo es una biblioteca dentro de cada programa

La aplicación, la CLI y el servidor MCP enlazan el núcleo y abren la base de datos cada uno por su cuenta.

- A favor: es lo más simple y no hay protocolo entre procesos.
- En contra: varios procesos escribiendo y sincronizando a la vez. Dos de ellos podrían abrir la misma cuenta IMAP y pisarse. Los permisos se aplicarían en cada cliente.

### B. Un demonio siempre encendido

Un proceso `cuelebred` es el dueño de todo. La aplicación es un cliente más.

- A favor: un único escritor, y los agentes funcionan sin ventana.
- En contra: hay que instalar y vigilar un servicio en tres sistemas operativos. La interfaz paga un salto entre procesos en cada consulta, incluido el desplazamiento por la lista de correos.

### C. Reutilizar `mailsync` de Mailspring

Se mantiene el binario en C++ y se construye lo demás alrededor.

- A favor: correo funcionando en semanas, con años de casos raros resueltos.
- En contra: el núcleo no sería Rust, que es el primer objetivo del proyecto. Heredaríamos su esquema y su compilación con CMake y vcpkg. La búsqueda vectorial, la IA y los permisos tendrían que vivir fuera del proceso que escribe los datos.

### D. Núcleo como biblioteca con un único anfitrión

El núcleo es una biblioteca. En cada momento un solo proceso, el **anfitrión**, lo tiene cargado: escribe en la base de datos, sincroniza y aplica los permisos. Los demás programas son clientes y hablan con él por un socket local.

El anfitrión es la aplicación de escritorio cuando está abierta. Si no lo está, lo es un proceso sin ventana que se arranca bajo demanda (`cuelebre daemon`).

## Decisión

Se propone la **opción D**.

```
 Aplicación (Tauri)      cuelebre (CLI)      cuelebre-mcp      Views
        │                      │                   │              │
        │ en proceso           └─────────┬─────────┘              │ puente de
        ▼                                ▼                        ▼ la aplicación
 ┌──────────────────────── anfitrión ─────────────────────────────────┐
 │  API del núcleo: consultas · tareas · suscripciones                │
 │  Permisos y auditoría                                              │
 │  Sincronización: una tarea asíncrona por cuenta                    │
 │  Almacenamiento: SQLite (un escritor) · FTS5 · vectores            │
 └────────────────────────────────────────────────────────────────────┘
```

### Reglas

1. **Un solo anfitrión por perfil.** Al arrancar toma un cerrojo sobre el directorio de datos. Si ya está tomado, el programa se conecta como cliente.
2. **Solo el anfitrión abre la base de datos.** Ningún cliente lee ni escribe el fichero SQLite directamente, tampoco en modo lectura. Así el esquema puede cambiar sin romper clientes y los permisos no se pueden saltar.
3. **Una cuenta, una tarea asíncrona.** Cada cuenta sincroniza en su propia tarea de Tokio dentro del anfitrión, no en un proceso aparte. Un fallo en una cuenta se captura y se reinicia sin afectar a las demás.
4. **La interfaz usa el núcleo en proceso.** Cuando la aplicación es el anfitrión, sus consultas son llamadas a función, sin socket.
5. **Los permisos viven en el núcleo.** Cada conexión se identifica como un cliente con un conjunto de permisos. La aplicación tiene todos; un agente, los que el usuario le haya concedido.

### API del núcleo

Tiene tres tipos de operación, iguales en proceso y por el socket:

- **Consultas**: lecturas sin efectos, como listar hilos o buscar.
- **Tareas**: cambios. Cada una aplica primero su efecto local, para que la interfaz responda al instante, y después su efecto remoto. Si el remoto falla, el local se deshace. Las tareas se guardan en disco y sobreviven a un reinicio.
- **Suscripciones**: flujo de cambios en los datos, para que cada cliente se mantenga al día sin sondear.

### Transporte para clientes externos

JSON-RPC 2.0, un mensaje por línea, sobre un socket de dominio Unix en macOS y Linux y una tubería con nombre en Windows. El socket solo es accesible para el usuario propietario. No se abre ningún puerto de red.

### Almacenamiento

SQLite con `rusqlite`, compilado dentro del binario y con FTS5. Modo WAL, una conexión de escritura y un grupo de conexiones de lectura. El almacén de vectores se decide en COE-36.

## Consecuencias

- **Los agentes funcionan con la ventana cerrada**, porque la CLI y el servidor MCP pueden arrancar el anfitrión sin ventana.
- **No hay servicio que instalar.** El anfitrión sin ventana se arranca al primer uso y se cierra tras un tiempo sin clientes. Arrancarlo con el sistema es una opción posterior.
- **El relevo entre anfitriones hay que diseñarlo.** Si el anfitrión sin ventana está activo y el usuario abre la aplicación, uno de los dos debe ceder. La propuesta inicial es que la aplicación pida al otro que termine y tome el cerrojo.
- **Un fallo grave del anfitrión detiene todas las cuentas.** Es el precio de no tener un proceso por cuenta. Se asume porque Rust elimina la mayor parte de los fallos de memoria que justificaban ese aislamiento en C++.
- **Una sola API que mantener.** La CLI y el servidor MCP quedan como adaptadores finos sobre el socket.
- **Se descarta reutilizar `mailsync`.** Sigue siendo la referencia para el modelo de datos, los identificadores estables de mensaje y el tratamiento de Gmail. Mantener un esquema parecido al suyo facilitará comparar resultados y la importación desde Mailspring (COE-63).

## Preguntas abiertas

- Qué hace el anfitrión sin ventana con las notificaciones de correo nuevo.
- Si las Views acceden por el puente de la aplicación o por el socket, como un cliente externo más.
- Cuánto tiempo sin clientes espera el anfitrión sin ventana antes de cerrarse, y si debe seguir sincronizando mientras tanto.
