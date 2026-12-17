// Imágenes que van dentro del texto de un mensaje (`cid:`). Solo mapas de bits: un SVG puede llevar de todo.
import { api, type Attachment } from './api';

export const RASTER = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'];
/** Por encima de esto no se meten en el marco: se enseñan como adjuntos. */
const INLINE_LIMIT = 10 * 1024 * 1024;

const CID = /\bcid:([^"'\s)>]+)/gi;

function dataUrl(data: ArrayBuffer, type: string): Promise<string> {
  return new Promise((done, fail) => {
    const r = new FileReader();
    r.onload = () => done(String(r.result));
    r.onerror = () => fail(r.error ?? new Error('no se ha podido leer la imagen'));
    r.readAsDataURL(new Blob([data], { type }));
  });
}

/** Cambia cada `cid:` del HTML por la imagen. Lo que `load` no encuentre se queda como estaba. */
export async function inlineImages(html: string, load: (cid: string) => Promise<{ data: ArrayBuffer; type: string } | null>): Promise<string> {
  const found = new Map<string, string>();
  for (const m of html.matchAll(CID)) found.set(m[1] ?? '', '');
  await Promise.all(
    [...found.keys()].map(async (cid) => {
      const image = await load(cid).catch(() => null);
      if (image && RASTER.includes(image.type)) found.set(cid, await dataUrl(image.data, image.type));
    }),
  );
  return html.replace(CID, (all, cid: string) => found.get(cid) || all);
}

/** Verdadero si el texto del mensaje enseña imágenes que vienen con él. */
export const hasOwnImages = (html: string, files: Attachment[]) => files.some((a) => a.inline && a.contentId !== null && html.includes(`cid:${a.contentId}`));

export function inlineMessageImages(messageId: number, html: string, files: Attachment[]): Promise<string> {
  return inlineImages(html, async (cid) => {
    const a = files.find((f) => f.contentId === cid && f.size <= INLINE_LIMIT);
    if (!a || !RASTER.includes(a.contentType)) return null;
    return { data: await (await api()).attachmentData(messageId, a.index), type: a.contentType };
  });
}
