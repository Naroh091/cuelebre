// SPDX-License-Identifier: GPL-3.0-only

//! Inicio de sesión con OAuth 2.0 para aplicaciones de escritorio.
//!
//! Sigue el flujo de código de autorización con PKCE y redirección a una
//! dirección local (RFC 8252): Cuelebre abre el navegador en la página del
//! proveedor, escucha en un puerto libre de `127.0.0.1` y recibe ahí el código,
//! que cambia por los testigos de acceso y de renovación.
//!
//! No hay servidor propio de por medio: el navegador habla con el proveedor y
//! el proveedor devuelve el control a esta máquina.

use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

/// Margen con el que un testigo se considera caducado antes de tiempo.
const EXPIRY_MARGIN: i64 = 60;
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);

/// Errores del inicio de sesión.
#[derive(Debug, thiserror::Error)]
pub enum OAuthError {
    #[error("no se pudo abrir un puerto local para recibir la respuesta: {0}")]
    Listen(std::io::Error),
    #[error("nadie completó el inicio de sesión en el navegador a tiempo")]
    Timeout,
    #[error("el proveedor rechazó el inicio de sesión: {0}")]
    Denied(String),
    #[error("la respuesta recibida no corresponde a este inicio de sesión")]
    StateMismatch,
    #[error("no se pudo contactar con el proveedor: {0}")]
    Http(#[from] reqwest::Error),
    #[error("el proveedor rechazó la petición: {0}")]
    Rejected(String),
    #[error("el proveedor respondió sin {0}")]
    Missing(&'static str),
    #[error("no se pudieron generar datos aleatorios: {0}")]
    Random(String),
    #[error("error de entrada/salida: {0}")]
    Io(#[from] std::io::Error),
}

type Result<T> = std::result::Result<T, OAuthError>;

/// Direcciones y permisos de un proveedor de identidad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthProvider {
    pub auth_url: String,
    pub token_url: String,
    /// Dirección que devuelve el correo del usuario, si el proveedor la tiene.
    pub userinfo_url: Option<String>,
    pub scopes: Vec<String>,
    /// Parámetros adicionales de la petición de autorización.
    pub auth_params: Vec<(String, String)>,
}

impl OAuthProvider {
    /// Google: acceso completo al correo por IMAP y SMTP, y la dirección de la cuenta.
    pub fn google() -> Self {
        Self {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
            userinfo_url: Some("https://openidconnect.googleapis.com/v1/userinfo".into()),
            scopes: vec![
                "https://mail.google.com/".into(),
                "openid".into(),
                "email".into(),
            ],
            // Sin esto Google solo entrega el testigo de renovación la primera vez.
            auth_params: vec![
                ("access_type".into(), "offline".into()),
                ("prompt".into(), "consent".into()),
            ],
        }
    }
}

/// Identidad de la aplicación ante el proveedor.
///
/// En una aplicación de escritorio el «secreto» no lo es: va dentro del
/// programa. Lo que protege el flujo es PKCE.
#[derive(Clone, PartialEq, Eq)]
pub struct OAuthClient {
    pub client_id: String,
    pub client_secret: Option<String>,
}

impl fmt::Debug for OAuthClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthClient")
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "…"))
            .finish()
    }
}

/// Testigos devueltos por el proveedor.
#[derive(Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access_token: String,
    /// Solo llega al iniciar sesión; al renovar, el proveedor puede omitirlo.
    pub refresh_token: Option<String>,
    /// Momento en que caduca el testigo de acceso (segundos Unix).
    pub expires_at: i64,
}

impl Tokens {
    /// Verdadero si el testigo de acceso ya no sirve o está a punto de caducar.
    pub fn is_expired(&self) -> bool {
        now() + EXPIRY_MARGIN >= self.expires_at
    }
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tokens")
            .field("access_token", &"…")
            .field("refresh_token", &self.refresh_token.as_ref().map(|_| "…"))
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

/// Base64 para URL, sin relleno (RFC 4648, sección 5).
fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, byte)| n | u32::from(*byte) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

fn random_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| OAuthError::Random(error.to_string()))?;
    Ok(base64url(&bytes))
}

/// Reto PKCE (método S256) que corresponde a un verificador.
fn challenge_for(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (b'+', _) => {
                out.push(b' ');
                i += 1;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parámetros de la consulta de una ruta como `/?code=…&state=…`.
fn query_params(target: &str) -> Vec<(String, String)> {
    let query = target.split_once('?').map_or("", |(_, query)| query);
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (percent_decode(key), percent_decode(value)))
        .collect()
}

/// Un inicio de sesión a medias: la dirección que hay que abrir en el
/// navegador y el puerto local que espera la respuesta.
#[derive(Debug)]
pub struct PendingLogin {
    /// Dirección que el usuario debe abrir en su navegador.
    pub url: String,
    listener: TcpListener,
    redirect_uri: String,
    state: String,
    verifier: String,
}

/// Prepara un inicio de sesión. `login_hint` propone una dirección de correo
/// para que el proveedor la muestre ya elegida.
pub async fn start_login(
    provider: &OAuthProvider,
    client: &OAuthClient,
    login_hint: Option<&str>,
) -> Result<PendingLogin> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(OAuthError::Listen)?;
    let port = listener.local_addr().map_err(OAuthError::Listen)?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}");
    let state = random_token()?;
    let verifier = random_token()?;

    let mut params: Vec<(&str, String)> = vec![
        ("response_type", "code".into()),
        ("client_id", client.client_id.clone()),
        ("redirect_uri", redirect_uri.clone()),
        ("scope", provider.scopes.join(" ")),
        ("state", state.clone()),
        ("code_challenge", challenge_for(&verifier)),
        ("code_challenge_method", "S256".into()),
    ];
    if let Some(hint) = login_hint {
        params.push(("login_hint", hint.into()));
    }
    for (key, value) in &provider.auth_params {
        params.push((key, value.clone()));
    }
    let query: Vec<String> = params
        .iter()
        .map(|(key, value)| format!("{}={}", percent_encode(key), percent_encode(value)))
        .collect();
    let separator = if provider.auth_url.contains('?') {
        '&'
    } else {
        '?'
    };
    Ok(PendingLogin {
        url: format!("{}{separator}{}", provider.auth_url, query.join("&")),
        listener,
        redirect_uri,
        state,
        verifier,
    })
}

const PAGE_DONE: &str = "Sesión iniciada. Ya puedes cerrar esta pestaña y volver a Cuelebre.";
const PAGE_FAILED: &str = "No se pudo iniciar sesión. Vuelve a Cuelebre para ver el motivo.";

fn page(message: &str) -> String {
    let body = format!(
        "<!doctype html><html lang=\"es\"><meta charset=\"utf-8\"><title>Cuelebre</title>\
         <body style=\"font:18px system-ui;margin:15vh auto;max-width:32em;padding:0 1em\">\
         <p>{message}</p></body></html>"
    );
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

impl PendingLogin {
    /// Dirección local a la que el proveedor devuelve el control.
    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// Espera la respuesta del navegador, sin cambiar todavía el código.
    async fn wait_for_code(&self) -> Result<String> {
        loop {
            let (stream, _) = self.listener.accept().await?;
            let mut reader = BufReader::new(stream);
            let mut request_line = String::new();
            reader.read_line(&mut request_line).await?;
            // El resto de la petición no interesa, pero hay que leerlo.
            let mut header = String::new();
            while reader.read_line(&mut header).await? > 2 {
                header.clear();
            }
            let target = request_line.split_whitespace().nth(1).unwrap_or("");
            let params = query_params(target);
            let get = |name: &str| {
                params
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.clone())
            };
            let outcome = match (get("code"), get("error"), get("state")) {
                // Peticiones ajenas al flujo, como el icono de la pestaña.
                (None, None, _) => None,
                (_, _, state) if state.as_deref() != Some(self.state.as_str()) => {
                    Some(Err(OAuthError::StateMismatch))
                }
                (_, Some(error), _) => Some(Err(OAuthError::Denied(error))),
                (Some(code), None, _) => Some(Ok(code)),
            };
            let mut stream = reader.into_inner();
            let response = match &outcome {
                Some(Ok(_)) => page(PAGE_DONE),
                Some(Err(_)) => page(PAGE_FAILED),
                None => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_owned(),
            };
            stream.write_all(response.as_bytes()).await?;
            stream.shutdown().await.ok();
            if let Some(outcome) = outcome {
                return outcome;
            }
        }
    }

    /// Espera a que el usuario termine en el navegador y cambia el código
    /// recibido por los testigos.
    pub async fn finish(
        self,
        provider: &OAuthProvider,
        client: &OAuthClient,
        timeout: Duration,
    ) -> Result<Tokens> {
        let code = tokio::time::timeout(timeout, self.wait_for_code())
            .await
            .map_err(|_| OAuthError::Timeout)??;
        let mut form = vec![
            ("grant_type", "authorization_code".to_owned()),
            ("code", code),
            ("redirect_uri", self.redirect_uri.clone()),
            ("code_verifier", self.verifier.clone()),
        ];
        request_tokens(provider, client, &mut form).await
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
    error: Option<String>,
    error_description: Option<String>,
}

fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(HTTP_TIMEOUT).build()?)
}

async fn request_tokens(
    provider: &OAuthProvider,
    client: &OAuthClient,
    form: &mut Vec<(&str, String)>,
) -> Result<Tokens> {
    form.push(("client_id", client.client_id.clone()));
    if let Some(secret) = &client.client_secret {
        form.push(("client_secret", secret.clone()));
    }
    let response = http_client()?
        .post(&provider.token_url)
        .form(form)
        .send()
        .await?;
    let status = response.status();
    let body: TokenResponse = response
        .json()
        .await
        .map_err(|_| OAuthError::Rejected(format!("respuesta no válida (HTTP {status})")))?;
    if let Some(error) = body.error {
        return Err(OAuthError::Rejected(match body.error_description {
            Some(description) => format!("{error}: {description}"),
            None => error,
        }));
    }
    Ok(Tokens {
        access_token: body
            .access_token
            .ok_or(OAuthError::Missing("testigo de acceso"))?,
        refresh_token: body.refresh_token,
        expires_at: now() + body.expires_in.unwrap_or(3600),
    })
}

/// Pide un testigo de acceso nuevo con el de renovación.
///
/// Si el proveedor responde `invalid_grant`, el usuario retiró el permiso o el
/// testigo caducó: hay que iniciar sesión de nuevo.
pub async fn refresh(
    provider: &OAuthProvider,
    client: &OAuthClient,
    refresh_token: &str,
) -> Result<Tokens> {
    let mut form = vec![
        ("grant_type", "refresh_token".to_owned()),
        ("refresh_token", refresh_token.to_owned()),
    ];
    request_tokens(provider, client, &mut form).await
}

/// Dirección de correo de la cuenta que acaba de iniciar sesión.
pub async fn fetch_email(provider: &OAuthProvider, access_token: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct UserInfo {
        email: Option<String>,
    }
    let url = provider
        .userinfo_url
        .as_ref()
        .ok_or(OAuthError::Missing("dirección de datos del usuario"))?;
    let response = http_client()?
        .get(url)
        .bearer_auth(access_token)
        .send()
        .await?
        .error_for_status()?;
    let info: UserInfo = response.json().await?;
    info.email.ok_or(OAuthError::Missing("dirección de correo"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[test]
    fn base64url_matches_the_rfc_examples() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn pkce_challenge_matches_the_rfc_example() {
        // RFC 7636, apéndice B.
        assert_eq!(
            challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn encoding_and_decoding_round_trip() {
        let value = "https://mail.google.com/ openid ñ&=+";
        assert_eq!(percent_decode(&percent_encode(value)), value);
        assert_eq!(percent_encode("a b/c"), "a%20b%2Fc");
        assert_eq!(
            query_params("/?code=4%2Fabc&state=x+y"),
            vec![
                ("code".to_owned(), "4/abc".to_owned()),
                ("state".to_owned(), "x y".to_owned())
            ]
        );
    }

    #[test]
    fn secrets_do_not_appear_in_debug_output() {
        let tokens = Tokens {
            access_token: "acceso-secreto".into(),
            refresh_token: Some("renovacion-secreta".into()),
            expires_at: 0,
        };
        let client = OAuthClient {
            client_id: "id".into(),
            client_secret: Some("secreto-cliente".into()),
        };
        let shown = format!("{tokens:?} {client:?}");
        for hidden in ["acceso-secreto", "renovacion-secreta", "secreto-cliente"] {
            assert!(!shown.contains(hidden), "{shown}");
        }
        assert!(tokens.is_expired());
    }

    /// Proveedor de mentira: responde a una petición de testigos y devuelve
    /// el cuerpo que recibió.
    async fn fake_token_endpoint(reply: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        let handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut received = Vec::new();
            let mut buffer = [0u8; 4096];
            let body = loop {
                let read = stream.read(&mut buffer).await.unwrap();
                received.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&received).into_owned();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length: usize = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse().ok())?
                        })
                        .unwrap_or(0);
                    if body.len() >= length {
                        break body.to_owned();
                    }
                }
                assert!(read > 0, "la petición se cortó");
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{reply}",
                reply.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            body
        });
        (url, handle)
    }

    fn provider(token_url: String) -> OAuthProvider {
        OAuthProvider {
            auth_url: "http://proveedor.test/auth".into(),
            token_url,
            userinfo_url: None,
            scopes: vec!["correo".into(), "openid".into()],
            auth_params: vec![("access_type".into(), "offline".into())],
        }
    }

    fn client() -> OAuthClient {
        OAuthClient {
            client_id: "cliente de prueba".into(),
            client_secret: Some("secreto".into()),
        }
    }

    /// Hace de navegador: visita la dirección local con los parámetros dados.
    async fn browser_returns(redirect_uri: &str, query: &str) -> String {
        let address = redirect_uri.trim_start_matches("http://");
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream
            .write_all(format!("GET /{query} HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

    #[tokio::test]
    async fn a_full_login_exchanges_the_code_with_pkce() {
        let (token_url, endpoint) = fake_token_endpoint(
            r#"{"access_token":"acceso","refresh_token":"renovacion","expires_in":3599}"#,
        )
        .await;
        let provider = provider(token_url);
        let pending = start_login(&provider, &client(), Some("ana@cuelebre.test"))
            .await
            .unwrap();

        let params = query_params(&pending.url);
        let param = |name: &str| {
            params
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| panic!("falta {name}"))
        };
        assert!(pending.url.starts_with("http://proveedor.test/auth?"));
        assert_eq!(param("client_id"), "cliente de prueba");
        assert_eq!(param("scope"), "correo openid");
        assert_eq!(param("code_challenge_method"), "S256");
        assert_eq!(param("access_type"), "offline");
        assert_eq!(param("login_hint"), "ana@cuelebre.test");
        assert_eq!(param("redirect_uri"), pending.redirect_uri());
        let (state, challenge) = (param("state"), param("code_challenge"));

        let redirect = pending.redirect_uri().to_owned();
        let browser = tokio::spawn(async move {
            // Una petición ajena no interrumpe la espera.
            let stray = browser_returns(&redirect, "favicon.ico").await;
            assert!(stray.starts_with("HTTP/1.1 404"));
            browser_returns(&redirect, &format!("?state={state}&code=4%2Fcodigo")).await
        });
        let tokens = pending
            .finish(&provider, &client(), Duration::from_secs(10))
            .await
            .unwrap();
        assert!(browser.await.unwrap().contains("Ya puedes cerrar"));
        assert_eq!(tokens.access_token, "acceso");
        assert_eq!(tokens.refresh_token.as_deref(), Some("renovacion"));
        assert!(!tokens.is_expired());

        let sent = query_params(&format!("?{}", endpoint.await.unwrap()));
        let sent = |name: &str| {
            sent.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| panic!("falta {name}"))
        };
        assert_eq!(sent("grant_type"), "authorization_code");
        assert_eq!(sent("code"), "4/codigo");
        assert_eq!(sent("client_secret"), "secreto");
        // El verificador enviado es el del reto que vio el proveedor.
        assert_eq!(challenge_for(&sent("code_verifier")), challenge);
    }

    #[tokio::test]
    async fn a_reply_with_the_wrong_state_is_refused() {
        let provider = provider("http://127.0.0.1:1/token".into());
        let pending = start_login(&provider, &client(), None).await.unwrap();
        let redirect = pending.redirect_uri().to_owned();
        let browser =
            tokio::spawn(
                async move { browser_returns(&redirect, "?state=otro&code=robado").await },
            );
        let result = pending
            .finish(&provider, &client(), Duration::from_secs(10))
            .await;
        assert!(matches!(result, Err(OAuthError::StateMismatch)));
        assert!(browser.await.unwrap().contains("No se pudo iniciar sesión"));
    }

    #[tokio::test]
    async fn a_refusal_in_the_browser_is_reported() {
        let provider = provider("http://127.0.0.1:1/token".into());
        let pending = start_login(&provider, &client(), None).await.unwrap();
        let (redirect, state) = (pending.redirect_uri().to_owned(), pending.state.clone());
        tokio::spawn(async move {
            browser_returns(&redirect, &format!("?state={state}&error=access_denied")).await
        });
        let result = pending
            .finish(&provider, &client(), Duration::from_secs(10))
            .await;
        assert!(matches!(result, Err(OAuthError::Denied(reason)) if reason == "access_denied"));
    }

    #[tokio::test]
    async fn waiting_for_the_browser_times_out() {
        let provider = provider("http://127.0.0.1:1/token".into());
        let pending = start_login(&provider, &client(), None).await.unwrap();
        let result = pending
            .finish(&provider, &client(), Duration::from_millis(50))
            .await;
        assert!(matches!(result, Err(OAuthError::Timeout)));
    }

    #[tokio::test]
    async fn refreshing_returns_a_new_access_token() {
        let (token_url, endpoint) =
            fake_token_endpoint(r#"{"access_token":"nuevo","expires_in":3599}"#).await;
        let tokens = refresh(&provider(token_url), &client(), "renovacion")
            .await
            .unwrap();
        assert_eq!(
            (tokens.access_token.as_str(), tokens.refresh_token),
            ("nuevo", None)
        );
        let sent = endpoint.await.unwrap();
        assert!(sent.contains("grant_type=refresh_token"));
        assert!(sent.contains("refresh_token=renovacion"));
    }

    #[tokio::test]
    async fn a_revoked_refresh_token_is_an_explicit_error() {
        let (token_url, _endpoint) = fake_token_endpoint(
            r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#,
        )
        .await;
        let result = refresh(&provider(token_url), &client(), "caducado").await;
        assert!(
            matches!(result, Err(OAuthError::Rejected(reason)) if reason.starts_with("invalid_grant"))
        );
    }
}
