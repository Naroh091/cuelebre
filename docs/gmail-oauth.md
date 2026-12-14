# Iniciar sesión con Gmail

Cuelebre entra en Gmail con el inicio de sesión de Google (OAuth 2.0) y después habla IMAP y SMTP con el testigo que recibe. No guarda tu contraseña de Google ni pasa por ningún servidor de Cuelebre.

Para que Google acepte el inicio de sesión hace falta una «aplicación OAuth» registrada en Google Cloud. Mientras Cuelebre no tenga la suya verificada (COE-18), cada persona que desarrolla usa una propia. Se crea una vez y lleva unos diez minutos.

## 1. Crear la aplicación en Google Cloud

1. Entra en <https://console.cloud.google.com/> y crea un proyecto, por ejemplo «Cuelebre desarrollo».
2. En **APIs y servicios → Biblioteca**, busca **Gmail API** y actívala.
3. En **APIs y servicios → Pantalla de consentimiento de OAuth** (Google Auth Platform):
   - Tipo de usuario: **Externo**. En una organización de Google Workspace puedes elegir **Interno** y saltarte los usuarios de prueba.
   - Rellena el nombre de la aplicación y los correos de contacto.
   - En **Acceso a los datos**, añade el permiso `https://mail.google.com/`.
   - En **Público**, deja la aplicación en modo **Prueba** y añade como **usuarios de prueba** las cuentas de Gmail con las que vayas a entrar.
4. En **APIs y servicios → Credenciales**, pulsa **Crear credenciales → ID de cliente de OAuth**:
   - Tipo de aplicación: **Aplicación de escritorio**.
   - Copia el **ID de cliente** y el **secreto de cliente**.

En una aplicación de escritorio ese «secreto» no protege nada por sí solo: viaja dentro del programa. Lo que protege el inicio de sesión es PKCE. Aun así, no lo subas al repositorio.

## 2. Iniciar sesión

```sh
export CUELEBRE_GOOGLE_CLIENT_ID="…apps.googleusercontent.com"
export CUELEBRE_GOOGLE_CLIENT_SECRET="…"

cargo run -p cuelebre-cli -- login gmail correo.db
```

Se abre el navegador con la página de Google. Al aceptar, el navegador vuelve a una dirección local (`http://127.0.0.1:<puerto>`) donde Cuelebre espera la respuesta. La cuenta queda guardada en `correo.db` y el testigo de renovación, en el llavero del sistema.

Como la aplicación está en modo de prueba, Google muestra el aviso «Google no ha verificado esta aplicación». Pulsa **Continuar**.

## 3. Traer el correo

```sh
cargo run -p cuelebre-cli -- sync correo.db tu.cuenta@gmail.com
cargo run -p cuelebre-cli -- threads correo.db tu.cuenta@gmail.com
cargo run -p cuelebre-cli -- search correo.db tu.cuenta@gmail.com factura
cargo run -p cuelebre-cli -- watch correo.db tu.cuenta@gmail.com
```

Las variables `CUELEBRE_GOOGLE_CLIENT_ID` y `CUELEBRE_GOOGLE_CLIENT_SECRET` tienen que seguir definidas: se usan para renovar el testigo de acceso en cada conexión.

Una cuenta de Gmail recién añadida trae los **500 mensajes más recientes de cada carpeta**, para que la primera prueba no descargue años de correo. Se cambia en cada orden con `--max N` o `--all`.

Para quitar la cuenta de este equipo, con su correo guardado y su testigo:

```sh
cargo run -p cuelebre-cli -- logout correo.db tu.cuenta@gmail.com
```

## Límites conocidos

- **El testigo caduca a los 7 días** mientras la aplicación de Google Cloud esté en modo de prueba con usuarios externos. Cuando ocurra, la sincronización falla con `invalid_grant` y hay que repetir `login gmail`. No pasa con aplicaciones internas de Workspace ni con una aplicación verificada.
- **Cada etiqueta de Gmail se trata como una carpeta.** Un mensaje con varias etiquetas se descarga una vez por cada una, y también desde «Todos». «Destacados» e «Importantes» no se descargan, porque solo repiten mensajes de otras carpetas. Se agrupa bien en hilos, pero ocupa más de lo necesario. El tratamiento propio de Gmail (una sola copia desde «Todos» y etiquetas aparte) está pendiente.
- En macOS, el llavero puede pedir permiso cada vez que se recompila el programa, porque el binario cambia.
- En Linux hace falta un servicio de secretos en marcha (GNOME Keyring o KWallet).

## Alternativa sin aplicación OAuth

Si la cuenta tiene la verificación en dos pasos, se puede crear una **contraseña de aplicación** en <https://myaccount.google.com/apppasswords> y usar el acceso con contraseña:

```sh
CUELEBRE_PASSWORD="la contraseña de aplicación" \
  cargo run -p cuelebre-cli -- login password correo.db tu.cuenta@gmail.com imap.gmail.com 993 smtp.gmail.com 465
cargo run -p cuelebre-cli -- sync correo.db tu.cuenta@gmail.com --max 500
```

Muchas organizaciones de Google Workspace tienen desactivadas las contraseñas de aplicación.
