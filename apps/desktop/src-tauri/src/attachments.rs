// SPDX-License-Identifier: GPL-3.0-only

//! Contenido de los adjuntos: se pide al servidor al abrir un mensaje y se
//! guarda en la caché del sistema. Un adjunto no es de fiar: su nombre se
//! limpia antes de usarlo y solo se abren con otro programa tipos de documento
//! conocidos, nunca ejecutables.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use cuelebre_core::store::{MessageSource, StoredAttachment};
use cuelebre_core::{NewAttachment, mime};
use cuelebre_sync::account::open_in_browser;
use cuelebre_sync::imap::ImapSession;
use tauri::{AppHandle, Manager, State};

use crate::AppState;
use crate::commands::{CommandResult, connection, text, with_store};

/// Lo que no se ha usado en este tiempo se borra de la caché al arrancar.
const KEEP_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Tipos que se pueden abrir con el programa del sistema. Quedan fuera los
/// ejecutables, los guiones, las páginas web y los documentos con macros.
const OPENABLE: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "heic", "tif", "tiff", "bmp", "txt", "csv", "rtf",
    "docx", "xlsx", "pptx", "odt", "ods", "odp", "pages", "numbers", "key", "epub", "mp3", "m4a",
    "wav", "ogg", "mp4", "mov", "ics", "vcf",
];

/// Nombre seguro para guardar un adjunto: sin rutas, caracteres de control ni
/// marcas de dirección de texto, que sirven para disfrazar la extensión.
pub fn safe_name(name: Option<&str>) -> String {
    let cleaned: String = name
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if r#"/\:*?"<>|"#.contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();
    if cleaned.is_empty() {
        return "adjunto".to_owned();
    }
    // Un nombre larguísimo se recorta por el medio para conservar la extensión.
    let chars: Vec<char> = cleaned.chars().collect();
    if chars.len() <= 120 {
        return cleaned.to_owned();
    }
    let start: String = chars[..90].iter().collect();
    let end: String = chars[chars.len() - 20..].iter().collect();
    format!("{start}…{end}")
}

/// Verdadero si el adjunto se puede abrir con el programa del sistema.
pub fn is_openable(name: Option<&str>) -> bool {
    let name = safe_name(name);
    Path::new(&name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| OPENABLE.contains(&extension.to_lowercase().as_str()))
}

fn cache_root(app: &AppHandle) -> CommandResult<PathBuf> {
    Ok(app.path().app_cache_dir().map_err(text)?.join("adjuntos"))
}

/// Carpeta de una cuenta en la caché. El identificador se codifica para que no
/// pueda salirse de ella.
fn account_dir(root: &Path, account_id: &str) -> PathBuf {
    root.join(
        account_id
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
    )
}

/// Borra de la caché lo que lleva mucho sin usarse.
pub fn prune(app: &AppHandle) {
    let Ok(root) = cache_root(app) else { return };
    let accounts = std::fs::read_dir(root).into_iter().flatten().flatten();
    for message in accounts.flat_map(|dir| std::fs::read_dir(dir.path()).into_iter().flatten()) {
        let Ok(message) = message else { continue };
        let old = message
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|time| {
                SystemTime::now()
                    .duration_since(time)
                    .is_ok_and(|age| age > KEEP_FOR)
            });
        if old {
            let _ = std::fs::remove_dir_all(message.path());
        }
    }
}

/// Borra de la caché los adjuntos de una cuenta que se quita.
pub fn forget_account(app: &AppHandle, account_id: &str) {
    if let Ok(root) = cache_root(app) {
        let _ = std::fs::remove_dir_all(account_dir(&root, account_id));
    }
}

/// Deja un adjunto en la caché y devuelve su ruta y su descripción.
async fn cached(
    app: &AppHandle,
    state: &State<'_, AppState>,
    message_id: i64,
    index: u32,
) -> CommandResult<(PathBuf, StoredAttachment)> {
    let source = with_store(state, |store| store.message_source(message_id))?
        .ok_or("el mensaje ya no está en este equipo")?;
    let attachment = source
        .attachments
        .iter()
        .find(|attachment| attachment.part_index == index)
        .cloned()
        .ok_or("el mensaje no tiene ese adjunto")?;
    let dir = account_dir(&cache_root(app)?, &source.account_id).join(&source.stable_id);
    let path = dir.join(index.to_string());

    // De uno en uno: el primero que pide un mensaje trae todos sus adjuntos y
    // los demás los encuentran ya guardados.
    let _turn = state.downloads.lock().await;
    if !path.is_file() {
        download(state, &source, &dir).await?;
    }
    if !path.is_file() {
        return Err("el servidor no ha devuelto ese adjunto".into());
    }
    Ok((path, attachment))
}

async fn download(
    state: &State<'_, AppState>,
    source: &MessageSource,
    dir: &Path,
) -> CommandResult<()> {
    let (settings, auth) = connection(state, &source.account_id).await?;
    let mut session = ImapSession::connect(&settings.imap_config(auth))
        .await
        .map_err(text)?;
    let raw = session
        .fetch_raw(&source.folder_path, source.uid)
        .await
        .map_err(text)?
        .ok_or("el mensaje ya no está en el servidor")?;
    let _ = session.logout().await;
    // Si la carpeta se ha renumerado, el mismo número puede ser otro mensaje.
    let same = mime::parse(&source.account_id, &raw)
        .is_some_and(|parsed| parsed.stable_id == source.stable_id);
    if !same {
        return Err(
            "el mensaje ha cambiado de sitio; inténtalo tras la próxima sincronización".into(),
        );
    }
    std::fs::create_dir_all(dir).map_err(text)?;
    for (index, data) in mime::attachment_contents(&raw) {
        // Se escribe aparte y se renombra para no dejar ficheros a medias.
        let partial = dir.join(format!("{index}.parcial"));
        std::fs::write(&partial, data).map_err(text)?;
        std::fs::rename(&partial, dir.join(index.to_string())).map_err(text)?;
    }
    Ok(())
}

/// Verdadero si el HTML de un mensaje enseña esa parte dentro del texto.
pub fn is_shown_in(html: Option<&str>, content_id: Option<&str>) -> bool {
    match (html, content_id) {
        (Some(html), Some(id)) if !id.is_empty() => html.contains(&format!("cid:{id}")),
        _ => false,
    }
}

/// Qué partes de un mensaje interesan.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    All,
    /// Solo las imágenes que enseña el texto.
    Images,
}

/// Adjuntos de un mensaje con su contenido, para ponerlos en un borrador.
pub async fn contents(
    app: &AppHandle,
    state: &State<'_, AppState>,
    message_id: i64,
    wanted: Wanted,
) -> CommandResult<Vec<NewAttachment>> {
    let source = with_store(state, |store| store.message_source(message_id))?
        .ok_or("el mensaje ya no está en este equipo")?;
    let html = with_store(state, |store| store.body(message_id))?.and_then(|(_, html)| html);
    let mut contents = Vec::new();
    for attachment in source.attachments {
        let shown = is_shown_in(html.as_deref(), attachment.content_id.as_deref());
        if wanted == Wanted::Images && !shown {
            continue;
        }
        let (path, attachment) = cached(app, state, message_id, attachment.part_index).await?;
        contents.push(NewAttachment {
            filename: safe_name(attachment.filename.as_deref()),
            content_type: attachment.content_type,
            // Muchos programas ponen identificador a ficheros corrientes.
            content_id: attachment.content_id.filter(|_| shown),
            data: std::fs::read(path).map_err(text)?,
        });
    }
    Ok(contents)
}

/// Caracteres de un adjunto que se dan a leer como mucho.
const TEXT_LIMIT: usize = 40_000;

/// Un adjunto como texto, para quien lo lee sin verlo. De los que no son
/// texto solo se dice qué son.
pub async fn as_text(
    app: &AppHandle,
    state: &State<'_, AppState>,
    message_id: i64,
    index: u32,
) -> CommandResult<String> {
    let (path, attachment) = cached(app, state, message_id, index).await?;
    let name = safe_name(attachment.filename.as_deref());
    let kind = attachment.content_type.to_ascii_lowercase();
    let textual = kind.starts_with("text/")
        || ["json", "xml", "csv", "yaml", "javascript"]
            .iter()
            .any(|word| kind.contains(word));
    let about = format!("{name} ({kind}, {} bytes)", attachment.size);
    if !textual {
        return Ok(format!("{about}. No es texto: no se puede leer aquí."));
    }
    let data = std::fs::read(path).map_err(text)?;
    let content = String::from_utf8_lossy(&data);
    let content = if kind.contains("html") {
        cuelebre_core::clean::strip_html(&content)
    } else {
        content.into_owned()
    };
    Ok(format!(
        "{about}\n\n{}",
        cuelebre_core::clean::truncate(&content, TEXT_LIMIT)
    ))
}

/// Contenido de un adjunto, en bruto, para dibujar su vista previa.
#[tauri::command]
pub async fn attachment_data(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: i64,
    index: u32,
) -> CommandResult<tauri::ipc::Response> {
    let (path, _) = cached(&app, &state, message_id, index).await?;
    Ok(tauri::ipc::Response::new(
        std::fs::read(path).map_err(text)?,
    ))
}

/// Crea un fichero nuevo en `dir` sin pisar los que haya: «a.pdf», «a (2).pdf»…
pub fn create_unique(dir: &Path, name: &str) -> std::io::Result<(std::fs::File, String)> {
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let mut number = 1;
    loop {
        let candidate = if number == 1 {
            name.to_owned()
        } else {
            format!("{stem} ({number}){extension}")
        };
        match std::fs::File::create_new(dir.join(&candidate)) {
            Ok(file) => return Ok((file, candidate)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && number < 1000 => {
                number += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Guarda un adjunto en la carpeta de descargas y devuelve el nombre que le ha
/// puesto.
#[tauri::command]
pub async fn save_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: i64,
    index: u32,
) -> CommandResult<String> {
    let (path, attachment) = cached(&app, &state, message_id, index).await?;
    let data = std::fs::read(path).map_err(text)?;
    let downloads = app.path().download_dir().map_err(text)?;
    let (mut file, name) =
        create_unique(&downloads, &safe_name(attachment.filename.as_deref())).map_err(text)?;
    file.write_all(&data).map_err(text)?;
    Ok(name)
}

/// Abre una copia del adjunto con el programa del sistema.
#[tauri::command]
pub async fn open_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: i64,
    index: u32,
) -> CommandResult<()> {
    let (path, attachment) = cached(&app, &state, message_id, index).await?;
    if !is_openable(attachment.filename.as_deref()) {
        return Err("por seguridad, este tipo de fichero no se abre desde Cuelebre".into());
    }
    let dir = path.with_extension("abrir");
    std::fs::create_dir_all(&dir).map_err(text)?;
    let copy = dir.join(safe_name(attachment.filename.as_deref()));
    std::fs::copy(&path, &copy).map_err(text)?;
    open_in_browser(copy.to_str().ok_or("ruta no válida")?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_escape_or_disguise_themselves() {
        assert_eq!(safe_name(Some("Factura nº 3.pdf")), "Factura nº 3.pdf");
        assert_eq!(safe_name(Some("../../.ssh/config")), "_.._.ssh_config");
        assert_eq!(safe_name(Some(r"C:\x\y.pdf")), "C__x_y.pdf");
        assert_eq!(safe_name(Some("foto\u{202e}gpj.exe")), "fotogpj.exe");
        assert_eq!(safe_name(Some("a\r\nb.txt")), "ab.txt");
        for empty in [None, Some(""), Some(" .. "), Some("...")] {
            assert_eq!(safe_name(empty), "adjunto");
        }
        let long = format!("{}.pdf", "ñ".repeat(400));
        assert!(safe_name(Some(&long)).chars().count() <= 120);
        assert!(safe_name(Some(&long)).ends_with(".pdf"));
    }

    #[test]
    fn only_known_documents_may_be_opened() {
        for good in ["a.pdf", "A.PDF", "foto.jpeg", "hoja.xlsx"] {
            assert!(is_openable(Some(good)), "{good}");
        }
        for bad in [
            "a.exe",
            "a.pdf.app",
            "a.command",
            "a.docm",
            "a.html",
            "a.svg",
            "a.dmg",
            "pdf",
            "foto\u{202e}gpj.exe",
        ] {
            assert!(!is_openable(Some(bad)), "{bad}");
        }
        assert!(!is_openable(None));
    }

    #[test]
    fn saving_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("cuelebre-adjuntos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let names: Vec<String> = (0..3)
            .map(|_| create_unique(&dir, "a.pdf").unwrap().1)
            .collect();
        assert_eq!(names, ["a.pdf", "a (2).pdf", "a (3).pdf"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn account_folders_stay_inside_the_cache() {
        let root = Path::new("/cache");
        assert_eq!(account_dir(root, "../x").parent(), Some(root));
    }
}
