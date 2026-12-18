// Datos de ejemplo para pintar una View sin tocar el correo de nadie: los usa la previsualización del
// editor, las portadas de las plantillas y el constructor, que así no necesita ver correo real.
const DAY = 86400;
const now = () => Math.floor(Date.now() / 1000);
const stamp = (secs: number) => {
  const d = new Date(secs * 1000);
  const two = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}`;
};

type Row = { thread: number; account: string; subject: string; from: string[]; date: string; messages: number; unread: number; snippet: string; folder: number; list?: boolean; text: string };

function rows(): Row[] {
  const t = now();
  const mk = (thread: number, ago: number, from: string, subject: string, text: string, extra: Partial<Row> = {}): Row => ({ thread, account: 'ejemplo', subject, from: [from], date: stamp(t - ago), messages: 1, unread: 1, snippet: text.slice(0, 110), folder: 1, text, ...extra });
  return [
    mk(1, 1800, 'Bea Castro <bea@ejemplo.test>', 'Fecha de lanzamiento', 'Ana, ¿nos das el visto bueno a la fecha? Si lo confirmas hoy, la imprenta entra el lunes.', { messages: 4 }),
    mk(2, 5400, 'Envíos Nalón <avisos@envios.example>', 'Tu pedido 48213 está en camino', 'Tu pedido 48213 (teclado mecánico) ha salido del almacén. Seguimiento: NL48213007ES. Entrega prevista: jueves.', { list: true }),
    mk(3, 9000, 'La Hoja del Lunes <hola@lahoja.example>', 'La Hoja del Lunes n.º 212', 'Diez años de correo lento. Esta semana hablamos con quien todavía escribe cartas a mano.', { list: true }),
    mk(4, DAY, 'Gorka Etxeberria <gorka@gestoria.example>', 'Factura 2026-118 de noviembre', 'Te adjunto la factura de noviembre, por un total de 1.452,00 €. Vence el día 30.', { unread: 0 }),
    mk(5, DAY + 4000, 'Helena Vidal <helena@estudio.example>', 'Revisión de diseño, jueves a las 10:00', 'Os convoco a la revisión de diseño del jueves. Traed las pantallas del flujo de alta.', { unread: 0, messages: 2 }),
    mk(6, 2 * DAY, 'Diana Rey <diana@ejemplo.test>', '¿Comemos el viernes?', 'Han abierto un sitio nuevo cerca de la oficina. ¿Te apuntas el viernes?', { unread: 0 }),
    mk(7, 3 * DAY, 'Papelería Urogallo <tienda@urogallo.example>', 'Recibo de tu compra: tinta y papel', 'Gracias por tu compra. Total: 38,90 €. Pedido entregado el martes.', { unread: 0, list: true }),
    mk(8, 4 * DAY, 'Banco del Sella <avisos@bancosella.example>', 'Tu extracto de noviembre', 'Ya puedes consultar tu extracto de noviembre en la banca en línea.', { unread: 0, list: true }),
    mk(9, 6 * DAY, 'Bea Castro <bea@ejemplo.test>', 'Portada, tercera prueba', 'Te paso la tercera prueba de portada. Me quedo con la del fondo oscuro.', { unread: 0 }),
    mk(10, 8 * DAY, 'La Hoja del Lunes <hola@lahoja.example>', 'La Hoja del Lunes n.º 211', 'Por qué seguimos imprimiendo billetes de tren.', { unread: 0, list: true }),
  ];
}

const email = (from: string) => /<(.+)>/.exec(from)?.[1] ?? from;
const publicRow = ({ folder: _f, list: _l, text: _t, ...row }: Row) => row;

/** Lo que guarda cada previsualización en su almacén privado. */
export type MockStore = Map<string, unknown>;

/** Responde a una llamada de la API con datos de ejemplo, con las mismas formas que la de verdad. */
export function mockCall(method: string, params: Record<string, unknown>, store: MockStore): unknown {
  const all = rows();
  const limit = Math.min(Number(params.limit) || 20, 50);
  switch (method) {
    case 'accounts':
      return [{ account: 'ejemplo', email: 'ana@ejemplo.test', name: 'Ana' }];
    case 'folders':
      return [
        { folder: 1, path: 'INBOX', role: 'inbox', total: all.length, unread: all.filter((r) => r.unread).length },
        { folder: 2, path: 'Archivo', role: 'archive', total: 240, unread: 0 },
        { folder: 3, path: 'Enviados', role: 'sent', total: 96, unread: 0 },
        { folder: 4, path: 'Papelera', role: 'trash', total: 3, unread: 0 },
      ];
    case 'threads':
      return all.slice(Number(params.offset) || 0).slice(0, limit).map(publicRow);
    case 'search': {
      const query = String(params.query ?? '').toLowerCase();
      const words = query.split(/\s+/).filter((w) => w && !w.includes(':'));
      const from = /from:(\S+)/.exec(query)?.[1];
      return all
        .filter((r) => (!from || r.from[0]!.toLowerCase().includes(from)) && words.every((w) => `${r.subject} ${r.text} ${r.from[0]}`.toLowerCase().includes(w)) && (!query.includes('is:unread') || r.unread))
        .slice(0, limit)
        .map((r) => ({ ...publicRow(r), excerpt: r.snippet }));
    }
    case 'counts': {
      const groups = new Map<string, { key: string; total: number; unread: number; last: number; name?: string }>();
      const t = now();
      all.forEach((r, i) => {
        const last = t - [1800, 5400, 9000, DAY, DAY + 4000, 2 * DAY, 3 * DAY, 4 * DAY, 6 * DAY, 8 * DAY][i]!;
        const key = params.by === 'day' ? r.date.slice(0, 10) : email(r.from[0]!);
        const g = groups.get(key) ?? { key, total: 0, unread: 0, last, ...(params.by === 'day' ? {} : { name: r.from[0]!.replace(/\s*<.+>/, '') }) };
        g.total += 1;
        g.unread += r.unread;
        g.last = Math.max(g.last, last);
        groups.set(key, g);
      });
      return [...groups.values()].sort((a, b) => (params.by === 'day' ? b.key.localeCompare(a.key) : b.total - a.total)).slice(0, limit);
    }
    case 'contacts':
      return [...new Set(all.map((r) => r.from[0]!))].filter((f) => f.toLowerCase().includes(String(params.query ?? '').toLowerCase())).slice(0, limit).map((f) => ({ name: f.replace(/\s*<.+>/, ''), email: email(f) }));
    case 'thread': {
      const r = all.find((x) => x.thread === Number(params.thread));
      if (!r) throw { code: 'not_found', message: `no se encuentra el hilo ${String(params.thread)}` };
      return { thread: r.thread, subject: r.subject, messages: [{ message: r.thread * 10, folder: 1, from: r.from, to: ['Ana <ana@ejemplo.test>'], cc: [], date: r.date, unread: !!r.unread, flagged: false, text: r.text, cut: false, attachments: [] }] };
    }
    case 'attachment':
      return 'Contenido de ejemplo de un adjunto.';
    case 'archive':
    case 'move':
    case 'mark':
      return { note: 'Hecho (de ejemplo).' };
    case 'draft':
      return { draft: 1, note: 'Guardado en borradores. No se ha enviado.' };
    case 'data.get':
      return store.get(String(params.key)) ?? null;
    case 'data.set':
      store.set(String(params.key), structuredClone(params.value));
      return null;
    case 'data.delete':
      store.delete(String(params.key));
      return null;
    case 'data.keys':
      return [...store.keys()].sort();
    case 'badge':
      return { badge: params.text ? String(params.text).slice(0, 4) : null };
    case 'ai.generate':
      return 'Respuesta de ejemplo del modelo: Bea necesita el visto bueno a la fecha de lanzamiento hoy.';
    default:
      throw { code: 'invalid', message: `la API no tiene \`${method}\`` };
  }
}

/** El permiso que pide cada método, como en el núcleo. */
export function needs(method: string): 'bodies' | 'modify' | 'ai' | null {
  if (method === 'thread' || method === 'attachment') return 'bodies';
  if (['archive', 'move', 'mark', 'draft'].includes(method)) return 'modify';
  if (method === 'ai.generate') return 'ai';
  return null;
}
