// Monta el documento que va dentro del iframe de una View.
//
// El código de la View no entra como <script>: la política de contenido de la aplicación solo deja
// ejecutar ahí el guion de arranque (`runtime.js`), que recibe el código aparte y lo ejecuta ya dentro del
// marco aislado. Por eso aquí se separa el marcado de los guiones.
import RUNTIME_CSS from './runtime.css?raw';
import RUNTIME_JS from './runtime.js?raw';

/** Lo que una View puede cargar: nada de fuera. Imágenes y letras solo incrustadas. */
const POLICY = "default-src 'none'; script-src 'unsafe-eval' 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-src 'none'; worker-src 'none'; webrtc 'block'";

export type ViewDoc = { srcdoc: string; code: string };

/**
 * Separa una View en su marcado y su código. El HTML se interpreta en un documento inerte: ahí no se
 * ejecuta nada ni se pide nada a la red.
 */
export function buildDoc(source: string): ViewDoc {
  const inert = new DOMParser().parseFromString(source, 'text/html');
  const code: string[] = [];
  for (const script of inert.querySelectorAll('script')) {
    // Los guiones de fuera no se cargan; los que traen su código, sí.
    if (!script.src && (!script.type || /^(text|application)\/javascript$|^module$/.test(script.type))) code.push(script.textContent ?? '');
    script.remove();
  }
  for (const el of inert.querySelectorAll('meta[http-equiv], base, link, iframe, frame, object, embed')) el.remove();
  // Los manejadores escritos en el marcado no funcionan dentro de la aplicación; se quitan para que
  // tampoco funcionen al probar en el navegador.
  for (const el of inert.querySelectorAll('*')) {
    for (const attr of [...el.attributes]) {
      if (/^on/i.test(attr.name) || (/^(href|src|action|formaction)$/i.test(attr.name) && /^\s*javascript:/i.test(attr.value))) el.removeAttribute(attr.name);
    }
  }
  const styles = [...inert.querySelectorAll('style')].map((s) => s.outerHTML).join('\n');
  for (const s of inert.querySelectorAll('style')) s.remove();
  const srcdoc = `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${POLICY}"><style>${RUNTIME_CSS}</style>${styles}<script>${RUNTIME_JS}</script></head><body>${inert.body.innerHTML}</body></html>`;
  return { srcdoc, code: code.join('\n;\n') };
}

/** Los colores y medidas del tema, para que la View los use. */
const TOKENS = ['bg', 'bg1', 'bg2', 'bg3', 'ink', 'ink2', 'mut', 'line', 'line2', 'acc', 'acc-text', 'bad', 'ok', 'gold', 'r1', 'r2', 'r3', 'ui'];

export function themeTokens(): Record<string, string> {
  const style = getComputedStyle(document.documentElement);
  const out: Record<string, string> = {};
  for (const name of TOKENS) {
    const value = style.getPropertyValue(`--${name}`).trim();
    if (value) out[name] = value;
  }
  return out;
}
