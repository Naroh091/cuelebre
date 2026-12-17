// Redactor: mensaje nuevo, respuesta, respuesta a todos y reenvío. Solo texto plano.
// El texto citado de un correo es contenido no fiable: aquí solo se maneja como texto y se pinta en un <textarea>.
import { errorText, type Address, type Message, type Thread } from './api';
import { app, threadKey } from './app.svelte';
import { addrName, fullTime } from './format';
import { ui } from './ui.svelte';

export type ComposeMode = 'new' | 'reply' | 'replyAll' | 'forward';
export type FieldName = 'to' | 'cc' | 'bcc';
/** Una dirección ya convertida en ficha. `raw` es lo que se escribió, para enseñarlo si no es válida. */
export type Chip = { name: string | null; email: string; valid: boolean; raw: string };

export type Editing = {
  id: number;
  mode: ComposeMode;
  accountId: string;
  to: Chip[];
  cc: Chip[];
  bcc: Chip[];
  /** Texto aún sin convertir en ficha en cada campo */
  pending: Record<FieldName, string>;
  showCc: boolean;
  subject: string;
  text: string;
  replyToMessageId: number | null;
  /** Hilo al pie del cual se escribe (respuestas y reenvíos); nulo si ocupa el panel de lectura. */
  threadKey: string | null;
  /** Qué había abierto en la lectura cuando el redactor ocupó el panel. */
  anchorKey: string | null;
  /** Para saber si se ha escrito algo desde que se abrió. */
  baseline: string;
  /** A quién se responde, para el rótulo. */
  about: string | null;
};

const EMAIL = /^[^\s@<>(),;:"]+@[^\s@<>(),;:"]+\.[^\s@<>(),;:"]{2,}$/;
const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

function toChip(a: Address): Chip {
  return { name: a.name, email: a.email, valid: EMAIL.test(a.email), raw: a.email };
}

/** Parte un texto en direcciones por comas o punto y coma (respetando comillas y «<…>») y acepta «Nombre <correo>». */
export function parseAddresses(text: string): Chip[] {
  const parts: string[] = [];
  let cur = '';
  let quoted = false;
  let angle = false;
  for (const ch of text) {
    if (ch === '"') quoted = !quoted;
    else if (ch === '<' && !quoted) angle = true;
    else if (ch === '>' && !quoted) angle = false;
    if ((ch === ',' || ch === ';' || ch === '\n') && !quoted && !angle) {
      parts.push(cur);
      cur = '';
    } else cur += ch;
  }
  parts.push(cur);
  return parts
    .map((p) => p.trim())
    .filter(Boolean)
    .map((raw) => {
      const m = /^"?([^"<]*?)"?\s*<([^<>]*)>$/.exec(raw);
      const email = (m ? (m[2] ?? '') : raw).trim();
      const name = m ? (m[1] ?? '').trim() || null : null;
      return { name, email, valid: EMAIL.test(email), raw };
    });
}

const prefixed = (subject: string, prefix: 'Re' | 'Fwd') => (new RegExp(`^\\s*${prefix === 'Re' ? 're' : 'fwd?'}\\s*:`, 'i').test(subject) ? subject : `${prefix}: ${subject}`);
const bodyOf = (m: Message) => (m.text ?? m.snippet ?? '').replace(/\r\n?/g, '\n').trimEnd();
const list = (as: Address[]) => as.map((a) => (a.name ? `${a.name} <${a.email}>` : a.email)).join(', ');

function quote(m: Message): string {
  const who = m.from[0] ? addrName(m.from[0]) : 'alguien';
  const lines = bodyOf(m).split('\n').map((l) => (l ? `> ${l}` : '>'));
  return `\n\nEl ${fullTime(m.date)}, ${who} escribió:\n${lines.join('\n')}\n`;
}

function forwarded(m: Message): string {
  return `\n\n---------- Mensaje reenviado ----------\nDe: ${list(m.from)}\nFecha: ${fullTime(m.date)}\nAsunto: ${m.subject}\nPara: ${list(m.to)}\n\n${bodyOf(m)}\n`;
}

class ComposeState {
  draft = $state<Editing | null>(null);
  sending = $state(false);
  error = $state<string | null>(null);
  #seq = 0;

  /** Al pie del hilo abierto, ocupando el panel, o guardado mientras se mira otra cosa. */
  place = $derived.by((): 'none' | 'inline' | 'panel' | 'parked' => {
    const d = this.draft;
    if (!d) return 'none';
    if (d.threadKey !== null) return d.threadKey === app.openKey ? 'inline' : 'parked';
    return d.anchorKey === app.openKey ? 'panel' : 'parked';
  });

  dirty = $derived.by(() => {
    const d = this.draft;
    return !!d && this.#signature(d) !== d.baseline;
  });

  #signature(d: Editing): string {
    const chips = (c: Chip[]) => c.map((x) => x.email).join(',');
    return JSON.stringify([d.text.trim(), d.subject.trim(), chips(d.to), chips(d.cc), chips(d.bcc), d.pending.to.trim(), d.pending.cc.trim(), d.pending.bcc.trim()]);
  }

  #open(d: Omit<Editing, 'id' | 'pending' | 'baseline' | 'anchorKey' | 'showCc'>) {
    const start = () => {
      const e: Editing = { ...d, id: ++this.#seq, pending: { to: '', cc: '', bcc: '' }, baseline: '', anchorKey: app.openKey, showCc: d.cc.length > 0 || d.bcc.length > 0 };
      e.baseline = this.#signature(e);
      this.error = null;
      this.draft = e;
    };
    // Si ya hay algo escrito en otro borrador, no se pierde sin preguntar.
    if (this.dirty) ui.ask('¿Descartar lo que estabas escribiendo?', 'Tienes un mensaje a medio escribir. Si empiezas otro, se pierde: todavía no se guardan borradores.', 'Descartar y empezar otro', start);
    else start();
  }

  /** Si ya se está escribiendo justo eso a la vista, lleva el foco allí en vez de empezar otro. */
  #resume(mode: ComposeMode): boolean {
    if (this.draft?.mode !== mode || (this.place !== 'inline' && this.place !== 'panel')) return false;
    const box = document.querySelector('.composer');
    if (box && !box.contains(document.activeElement)) box.querySelector('textarea')?.focus();
    return true;
  }

  /** Mensaje nuevo desde la cuenta de la carpeta actual (o la primera). */
  startNew() {
    if (this.sending || this.#resume('new')) return;
    const v = app.view;
    const accountId = (v.kind === 'folder' && v.accountId) || app.openThread?.accountId || app.accounts[0]?.id;
    if (!accountId) return;
    this.#open({ mode: 'new', accountId, to: [], cc: [], bcc: [], subject: '', text: '', replyToMessageId: null, threadKey: null, about: null });
  }

  /** Responde o reenvía un mensaje del hilo abierto. */
  respond(mode: Exclude<ComposeMode, 'new'>, t: Thread, m: Message) {
    if (this.sending) return;
    const own = app.account(t.accountId)?.email ?? '';
    const from = m.from[0];
    let to: Address[] = [];
    let cc: Address[] = [];
    if (mode !== 'forward') {
      // A quien pidió el remitente; si no, al remitente. Si el mensaje es tuyo, a quienes se lo enviaste.
      to = m.replyTo.length ? m.replyTo : from && same(from.email, own) ? m.to : m.from;
      if (mode === 'replyAll') {
        const seen = new Set([own.toLowerCase(), ...to.map((a) => a.email.toLowerCase())]);
        for (const a of [...m.to, ...m.cc]) {
          const k = a.email.toLowerCase();
          if (!seen.has(k)) {
            seen.add(k);
            cc.push(a);
          }
        }
      }
    }
    this.#open({
      mode,
      accountId: t.accountId,
      to: to.map(toChip),
      cc: cc.map(toChip),
      bcc: [],
      subject: prefixed(m.subject || t.subject, mode === 'forward' ? 'Fwd' : 'Re'),
      text: mode === 'forward' ? forwarded(m) : quote(m),
      replyToMessageId: mode === 'forward' ? null : m.id,
      threadKey: threadKey(t),
      about: mode === 'forward' ? null : to.map(addrName).join(', ') || null,
    });
  }

  /** Responde o reenvía el último mensaje del hilo abierto (atajos y barra de la lectura). */
  respondLast(mode: Exclude<ComposeMode, 'new'>) {
    if (this.#resume(mode)) return;
    const t = app.openThread;
    const m = app.messages[app.messages.length - 1];
    if (t && m && !app.messagesLoading) this.respond(mode, t, m);
  }

  /** Convierte en fichas lo escrito en un campo. */
  commit(field: FieldName) {
    const d = this.draft;
    if (!d) return;
    const text = d.pending[field];
    if (!text.trim()) return;
    const known = new Set(d[field].map((c) => c.email.toLowerCase()));
    for (const c of parseAddresses(text)) {
      if (c.valid && known.has(c.email.toLowerCase())) continue;
      known.add(c.email.toLowerCase());
      d[field].push(c);
    }
    d.pending[field] = '';
  }

  async send() {
    const d = this.draft;
    if (!d || this.sending) return;
    (['to', 'cc', 'bcc'] as const).forEach((f) => this.commit(f));
    const all = [...d.to, ...d.cc, ...d.bcc];
    const bad = all.filter((c) => !c.valid);
    if (bad.length) {
      this.error = bad.length === 1 ? `«${bad[0]?.raw}» no es una dirección de correo válida. Corrígela o quítala para poder enviar.` : `Hay ${bad.length} direcciones que no son válidas (${bad.map((c) => `«${c.raw}»`).join(', ')}). Corrígelas o quítalas para poder enviar.`;
      return;
    }
    if (!all.length) {
      this.error = 'Añade al menos un destinatario en «Para».';
      return;
    }
    const plain = (c: Chip[]): Address[] => c.map(({ name, email }) => ({ name, email }));
    this.sending = true;
    this.error = null;
    try {
      const r = await app.send({ accountId: d.accountId, to: plain(d.to), cc: plain(d.cc), bcc: plain(d.bcc), subject: d.subject.trim(), text: d.text, replyToMessageId: d.replyToMessageId });
      if (this.draft === d) this.draft = null;
      if (r.warning) app.say(`Mensaje enviado. ${r.warning}`, false, 9000);
      else app.say('Mensaje enviado.');
    } catch (e) {
      // No se envió nada: el redactor sigue abierto con el texto intacto y el motivo a la vista.
      this.error = errorText(e);
    } finally {
      this.sending = false;
    }
  }

  /** Cierra el redactor; si hay algo escrito, pregunta antes. */
  discard() {
    if (!this.draft || this.sending) return;
    const close = () => {
      this.draft = null;
      this.error = null;
    };
    if (this.dirty) ui.ask('¿Descartar este mensaje?', 'Se perderá lo que has escrito: todavía no se guardan borradores.', 'Descartar', close);
    else close();
  }

  /** Vuelve al borrador que quedó guardado al mirar otra conversación. */
  resume() {
    const d = this.draft;
    if (!d) return;
    const t = d.threadKey === null ? null : app.threads.find((x) => threadKey(x) === d.threadKey);
    if (t) void app.open(t);
    else {
      d.threadKey = null;
      d.anchorKey = app.openKey;
    }
  }
}

export const compose = new ComposeState();
