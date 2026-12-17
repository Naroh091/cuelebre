// Vistas previas de adjuntos. Un adjunto no es de fiar: las imágenes solo se pintan en <img> y en formatos
// de mapa de bits (nunca SVG), y los PDF los dibuja pdf.js en un lienzo, sin ejecutar lo que lleven dentro.
import type { PDFDocumentProxy } from 'pdfjs-dist';
import { app } from './app.svelte';
import type { Attachment } from './api';

export type Kind = 'image' | 'pdf' | 'other';

/** Por encima de este tamaño no se descarga nada hasta que el usuario lo pide. */
export const AUTO_LIMIT = 15 * 1024 * 1024;
const MAX_PAGES = 40;

const IMAGES: Record<string, string> = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp' };

const extension = (a: Attachment) => (a.filename?.includes('.') ? (a.filename.split('.').pop() ?? '') : '').toLowerCase();

function imageType(a: Attachment): string | null {
  return Object.values(IMAGES).find((t) => t === a.contentType) ?? IMAGES[extension(a)] ?? null;
}

export function kindOf(a: Attachment): Kind {
  if (a.contentType === 'application/pdf' || extension(a) === 'pdf') return 'pdf';
  return imageType(a) ? 'image' : 'other';
}

// Los últimos contenidos vistos, para no volver a leerlos al pasar de la miniatura a la vista rápida.
const recent = new Map<string, Promise<ArrayBuffer>>();

function load(messageId: number, a: Attachment): Promise<ArrayBuffer> {
  const key = `${messageId}:${a.index}:${a.size}`;
  const found = recent.get(key);
  if (found) return found;
  const data = app.attachmentData(messageId, a.index);
  recent.set(key, data);
  data.catch(() => recent.delete(key));
  const oldest = recent.keys().next().value;
  if (recent.size > 8 && oldest !== undefined) recent.delete(oldest);
  return data;
}

/** Dirección temporal de una imagen. Quien la pide la libera con URL.revokeObjectURL. */
export async function imageUrl(messageId: number, a: Attachment): Promise<string> {
  const data = await load(messageId, a);
  return URL.createObjectURL(new Blob([data], { type: imageType(a) ?? 'image/png' }));
}

async function openPdf(messageId: number, a: Attachment): Promise<PDFDocumentProxy> {
  const data = await load(messageId, a);
  const pdfjs = await import('pdfjs-dist/legacy/build/pdf.mjs');
  if (!pdfjs.GlobalWorkerOptions.workerPort) {
    pdfjs.GlobalWorkerOptions.workerPort = new Worker(new URL('pdfjs-dist/legacy/build/pdf.worker.mjs', import.meta.url), { type: 'module' });
  }
  // pdf.js se queda con el búfer que recibe: se le da una copia.
  return pdfjs.getDocument({ data: new Uint8Array(data.slice(0)), useSystemFonts: true, enableXfa: false }).promise;
}

async function drawPage(doc: PDFDocumentProxy, number: number, width: number): Promise<HTMLCanvasElement> {
  const page = await doc.getPage(number);
  const ratio = Math.min(devicePixelRatio || 1, 2);
  const viewport = page.getViewport({ scale: (width * ratio) / page.getViewport({ scale: 1 }).width });
  const canvas = document.createElement('canvas');
  canvas.width = Math.round(viewport.width);
  canvas.height = Math.round(viewport.height);
  await page.render({ canvas, viewport }).promise;
  return canvas;
}

/** Pinta las páginas de un PDF dentro de `box`, hasta `limit`. Devuelve cuántas páginas tiene. `alive` permite abandonar a medias. */
export async function drawPdf(messageId: number, a: Attachment, box: HTMLElement, width: number, limit: number, alive: () => boolean): Promise<number> {
  const doc = await openPdf(messageId, a);
  try {
    const total = doc.numPages;
    for (let n = 1; n <= Math.min(total, limit, MAX_PAGES) && alive(); n++) {
      const canvas = await drawPage(doc, n, width);
      if (!alive()) break;
      canvas.setAttribute('role', 'img');
      canvas.setAttribute('aria-label', `Página ${n} de ${total}`);
      box.append(canvas);
    }
    return total;
  } finally {
    void doc.loadingTask.destroy();
  }
}
