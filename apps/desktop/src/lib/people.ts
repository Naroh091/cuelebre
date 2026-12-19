// El color de cada persona dentro de un hilo.
import type { Address, Message } from './api';

/** El tono de quien usa la aplicación: el del acento. */
export const SELF_HUE = 275;
const HUES = [205, 150, 65, 350, 25, 310, 180, 100];

function hash(text: string): number {
  let h = 0;
  for (let i = 0; i < text.length; i++) h = (h * 31 + text.charCodeAt(i)) >>> 0;
  return h;
}

/**
 * Reparte tonos entre quienes escriben en un hilo. Cada persona parte del suyo de siempre (sale de su dirección) y,
 * si otra del mismo hilo ya lo tiene, pasa al siguiente libre: así casi siempre se la ve del mismo color y nunca
 * comparte color con otra mientras haya tonos.
 */
export function threadHues(messages: Message[], isSelf: (a: Address) => boolean): Map<string, number> {
  const hues = new Map<string, number>();
  const taken = new Set<number>();
  for (const m of messages) {
    const from = m.from[0];
    if (!from) continue;
    const email = from.email.toLowerCase();
    if (hues.has(email)) continue;
    if (isSelf(from)) {
      hues.set(email, SELF_HUE);
      continue;
    }
    let at = hash(email) % HUES.length;
    for (let tries = 0; tries < HUES.length && taken.has(at); tries++) at = (at + 1) % HUES.length;
    taken.add(at);
    hues.set(email, HUES[at] ?? SELF_HUE);
  }
  return hues;
}
