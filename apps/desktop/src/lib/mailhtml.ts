// Documento aislado para pintar el HTML de un correo. El contenido de un correo NO es fiable:
// solo se muestra dentro de un <iframe sandbox> sin scripts, y con una política de seguridad de
// contenido en el propio documento que corta toda petición de red.

/** Permisos del iframe: ninguno salvo abrir enlaces fuera (en pestaña o navegador aparte). Sin scripts, sin mismo origen, sin formularios. */
export const MAIL_SANDBOX = 'allow-popups allow-popups-to-escape-sandbox';

/**
 * Permisos del iframe en el panel de lectura. Añade el mismo origen, y solo eso: sigue sin scripts ni
 * formularios, así que el correo no puede ejecutar nada. Sirve para que la aplicación mida el documento y
 * el mensaje ocupe justo lo que mide. Decisión del usuario; lo que se cede es una capa: si un fallo dejase
 * correr un script ahí dentro, tendría el origen de la aplicación.
 */
export const READER_SANDBOX = `allow-same-origin ${MAIL_SANDBOX}`;

function csp(allowRemoteImages: boolean): string {
  return [
    "default-src 'none'",
    `img-src data: cid:${allowRemoteImages ? ' https:' : ''}`,
    "style-src 'unsafe-inline'",
    "form-action 'none'",
    "base-uri 'none'",
  ].join('; ');
}

// Fondo claro siempre: casi todo el correo HTML está diseñado sobre blanco y forzarle el tema oscuro lo rompe.
const BASE_STYLE = `html{color-scheme:light}body{margin:0;padding:14px 16px;background:#fff;color:#1c1c24;font:14.5px/1.6 system-ui,-apple-system,"Segoe UI",sans-serif;overflow-wrap:anywhere}img{max-width:100%;height:auto}table{max-width:100%}a{color:#3f30c4}blockquote{margin:0 0 .8em;padding-left:12px;border-left:3px solid #d3d7e3;color:#5c6276}pre{white-space:pre-wrap}`;

/** Envuelve el HTML del correo. La política va la primera en <head>, antes de cualquier cosa del mensaje. */
export function mailDocument(html: string, allowRemoteImages: boolean): string {
  return `<!doctype html><html lang="es"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${csp(allowRemoteImages)}"><meta name="referrer" content="no-referrer"><base target="_blank"><style>${BASE_STYLE}</style></head><body>${html}</body></html>`;
}

/** Si el mensaje intenta cargar algo de la red (imágenes o fondos). */
export function hasRemoteContent(html: string): boolean {
  return /<(img|input|video|audio|source|link)\b[^>]*\b(src|srcset|href|poster)\s*=\s*["']?\s*(https?:)?\/\//i.test(html) || /url\(\s*["']?\s*(https?:)?\/\//i.test(html) || /\bbackground\s*=\s*["']?\s*https?:/i.test(html);
}

/** Altura aproximada del contenido, para antes de poder medirlo y para los marcos que no se pueden medir. */
export function estimateHeight(html: string, width: number): number {
  const text = html.replace(/<(style|script)[\s\S]*?<\/\1>/gi, '').replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ');
  const blocks = (html.match(/<(p|div|tr|li|h[1-6]|br|table)\b/gi) ?? []).length;
  let images = 0;
  for (const m of html.matchAll(/<img\b[^>]*>/gi)) {
    const h = /\bheight\s*=\s*["']?(\d+)/i.exec(m[0]);
    images += h ? Math.min(Number(h[1]), 480) : 0;
  }
  const perLine = Math.max(30, Math.floor(Math.min(width, 640) / 7.4));
  // Se peca por exceso: un hueco en blanco molesta menos que una barra de desplazamiento dentro del mensaje.
  return Math.round((70 + (text.length / perLine) * 24 + blocks * 20 + images) * 1.15);
}
