// Textos derivados de los datos: fechas en español, nombres de carpeta, iniciales, tamaños.
import type { Address, Folder, FolderRole } from './api';

const LOCALE = 'es-ES';
const hm = new Intl.DateTimeFormat(LOCALE, { hour: 'numeric', minute: '2-digit' });
const wd = new Intl.DateTimeFormat(LOCALE, { weekday: 'short' });
const dm = new Intl.DateTimeFormat(LOCALE, { day: 'numeric', month: 'short' });
const dmy = new Intl.DateTimeFormat(LOCALE, { day: 'numeric', month: 'short', year: 'numeric' });
const full = new Intl.DateTimeFormat(LOCALE, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric', hour: 'numeric', minute: '2-digit' });

const noDot = (s: string) => s.replace(/\./g, '');
const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();

/** Hora relativa para la lista: «10:42», «Ayer», «vie», «8 dic», «8 dic 2025». */
export function relTime(secs: number | null, now = new Date()): string {
  if (secs === null) return '';
  const d = new Date(secs * 1000);
  const days = Math.round((startOfDay(now) - startOfDay(d)) / 86_400_000);
  if (days <= 0) return hm.format(d);
  if (days === 1) return 'Ayer';
  if (days < 7) return noDot(wd.format(d));
  if (d.getFullYear() === now.getFullYear()) return noDot(dm.format(d));
  return noDot(dmy.format(d));
}

/** Fecha para la cabecera de un mensaje: «Hoy, 10:42», «Ayer, 19:40», «vie 11 dic, 16:05». */
export function msgTime(secs: number | null, now = new Date()): string {
  if (secs === null) return '';
  const d = new Date(secs * 1000);
  const days = Math.round((startOfDay(now) - startOfDay(d)) / 86_400_000);
  if (days <= 0) return `Hoy, ${hm.format(d)}`;
  if (days === 1) return `Ayer, ${hm.format(d)}`;
  const day = d.getFullYear() === now.getFullYear() ? dm.format(d) : dmy.format(d);
  return noDot(`${wd.format(d)} ${day}, ${hm.format(d)}`);
}

export function fullTime(secs: number | null): string {
  return secs === null ? '' : full.format(new Date(secs * 1000));
}

/** «hace un momento», «hace 5 min», «hace 2 h», o la fecha. */
export function ago(secs: number | null, now = Date.now()): string {
  if (secs === null) return 'todavía no';
  const s = Math.max(0, Math.floor(now / 1000) - secs);
  if (s < 90) return 'hace un momento';
  if (s < 3600) return `hace ${Math.round(s / 60)} min`;
  if (s < 86_400) return `hace ${Math.round(s / 3600)} h`;
  return relTime(secs).toLowerCase();
}

export function addrName(a: Address): string {
  return a.name?.trim() || a.email;
}

/** Nombre corto para la lista: el de pila si es una persona, entero si parece una entidad. */
export function shortName(a: Address): string {
  const n = addrName(a);
  return n.includes('@') ? (n.split('@')[0] ?? n) : n;
}

export function initials(a: Address | undefined): string {
  if (!a) return '?';
  const words = addrName(a).replace(/@.*/, '').split(/[\s._-]+/).filter(Boolean);
  return (words.slice(0, 2).map((w) => w[0]).join('') || '?').toUpperCase();
}

const ROLE_NAMES: Record<FolderRole, string> = {
  inbox: 'Bandeja de entrada',
  drafts: 'Borradores',
  sent: 'Enviados',
  archive: 'Archivo',
  all: 'Todo el correo',
  flagged: 'Destacados',
  important: 'Importantes',
  junk: 'Correo no deseado',
  trash: 'Papelera',
};
const ROLE_ORDER: FolderRole[] = ['inbox', 'flagged', 'important', 'drafts', 'sent', 'archive', 'all', 'junk', 'trash'];
const ROLE_ICONS: Record<FolderRole, string> = {
  inbox: 'inbox',
  drafts: 'draft',
  sent: 'send',
  archive: 'archive',
  all: 'mail',
  flagged: 'star',
  important: 'tag',
  junk: 'shield',
  trash: 'trash',
};

/** Nombre visible: en español si la carpeta tiene un papel conocido; si no, su nombre tal cual. */
export function folderName(f: Folder): string {
  return f.role ? ROLE_NAMES[f.role] : f.name;
}
export function folderIcon(f: Folder): string {
  return f.role ? ROLE_ICONS[f.role] : 'folder';
}

/** Carpetas con papel primero, en orden fijo; luego el resto por nombre. Las no seleccionables se omiten. */
export function sortFolders(folders: Folder[]): Folder[] {
  const rank = (f: Folder) => (f.role ? ROLE_ORDER.indexOf(f.role) : ROLE_ORDER.length);
  return folders
    .filter((f) => f.selectable)
    .sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name, LOCALE, { sensitivity: 'base' }));
}

export function fileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const nf = new Intl.NumberFormat(LOCALE, { maximumFractionDigits: 1 });
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${nf.format(bytes / (1024 * 1024))} MB`;
}

export function fileExt(name: string | null, contentType: string): string {
  const ext = name?.includes('.') ? name.split('.').pop() : contentType.split('/').pop();
  return (ext ?? '').slice(0, 4).toUpperCase() || '?';
}

export type TextPart = { text: string; href?: string };
/** Parte un texto plano en trozos, marcando los enlaces http(s) y los correos. Nunca produce HTML. */
export function linkify(text: string): TextPart[] {
  const re = /(https?:\/\/[^\s<>"')\]]+[^\s<>"')\].,;:!?])|([\w.+-]+@[\w-]+(?:\.[\w-]+)+)/g;
  const parts: TextPart[] = [];
  let last = 0;
  for (const m of text.matchAll(re)) {
    const i = m.index ?? 0;
    if (i > last) parts.push({ text: text.slice(last, i) });
    parts.push({ text: m[0], href: m[1] ? m[0] : `mailto:${m[0]}` });
    last = i + m[0].length;
  }
  if (last < text.length) parts.push({ text: text.slice(last) });
  return parts;
}

/** Fecha de hoy para la hoja de calendario. */
export function today(now = new Date()) {
  const f = (o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(LOCALE, o).format(now);
  return {
    day: now.getDate(),
    weekday: f({ weekday: 'long' }),
    weekdayShort: noDot(f({ weekday: 'short' })),
    month: f({ month: 'long' }),
    monthShort: noDot(f({ month: 'short' })),
    long: f({ weekday: 'long', day: 'numeric', month: 'long' }),
  };
}

/** Color de cada cuenta: el acento del tema, su segundo color y, a partir de ahí, tonos repartidos. */
export function accountColor(index: number): string {
  if (index <= 0) return 'var(--acc)';
  if (index === 1) return 'var(--ac2)';
  return `hsl(${(index * 97 + 160) % 360} 45% 50%)`;
}
