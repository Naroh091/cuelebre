// Redactor: mensaje nuevo, respuesta, respuesta a todos y reenvío, con formato, imágenes y adjuntos.
// Lo escrito se guarda solo: en este equipo al hacer una pausa y en el servidor al cerrar o tras un rato sin escribir.
// El mensaje citado es contenido no fiable: de él se ocupa richtext.ts, que nunca lo interpreta en la interfaz.
import { api, errorText, type Address, type AppRequest, type DraftFile, type DraftInput, type DraftMode, type Message, type SavedDraft, type Thread } from './api';
import { app, threadKey } from './app.svelte';
import { addrName, fullTime } from './format';
import { RASTER, inlineImages } from './images';
import { assemble, disassemble, linesHtml, normalize, quoted, signatureHtml, type Body, type ImageSource, type Original } from './richtext';
import { settings } from './settings.svelte';
import { ui } from './ui.svelte';

export type ComposeMode = DraftMode;
export type FieldName = 'to' | 'cc' | 'bcc';
/** Una dirección ya convertida en ficha. `raw` es lo que se escribió, para enseñarlo si no es válida. */
export type Chip = { name: string | null; email: string; valid: boolean; raw: string };

/** Pausa al escribir tras la que se guarda en este equipo. */
const SAVE_MS = 600;
/** Pausa tras la que se sube al servidor sin cerrar el borrador. */
const UPLOAD_MS = 15_000;
/** Con más adjuntos que esto, solo se sube al cerrar: cada versión viaja entera. */
const UPLOAD_LIMIT = 5 * 1024 * 1024;
/** Lo que pueden ocupar juntos los adjuntos (`MAX_ATTACHMENTS` en el núcleo). */
const FILES_LIMIT = 25 * 1024 * 1024;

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
  /** Cuerpo del mensaje. Los mensajes citados van aparte y `html` y `text` solo marcan su sitio. */
  html: string;
  text: string;
  originals: Original[];
  /** No hay nada escrito, aparte de la firma. */
  empty: boolean;
  files: DraftFile[];
  /** Nombres de los ficheros que se están añadiendo. */
  attaching: string[];
  replyToMessageId: number | null;
  /** Hilo al pie del cual se escribe (respuestas y reenvíos); nulo si ocupa el panel de lectura. */
  threadKey: string | null;
  /** Qué había abierto en la lectura cuando el redactor ocupó el panel. */
  anchorKey: string | null;
  /** Borrador guardado en este equipo; nulo mientras no haya nada que guardar. */
  draftId: number | null;
  /** Mensaje de la carpeta de borradores del que salió, si se abrió desde allí. */
  messageId: number | null;
  /** Para saber si se ha cambiado algo desde que se abrió. */
  baseline: string;
  baseFiles: string;
  /** Lo último que se guardó. */
  saved: string | null;
  saving: boolean;
  /** Empezó aquí: si se cierra sin escribir nada, no queda rastro. */
  fresh: boolean;
  /** Se escribió en otro programa. */
  foreign: boolean;
  /** A quién se responde, para el rótulo. */
  about: string | null;
};

const EMAIL = /^[^\s@<>(),;:"]+@[^\s@<>(),;:"]+\.[^\s@<>(),;:"]{2,}$/;
export const isEmail = (s: string) => EMAIL.test(s.trim());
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
/** Ancho con el que entra en el texto una imagen grande. */
const IMAGE_WIDTH = 600;
const list = (as: Address[]) => as.map((a) => (a.name ? `${a.name} <${a.email}>` : a.email)).join(', ');

/** Cuerpo con el que se empieza: sitio para escribir, la firma y el mensaje citado. */
function startBody(accountId: string, mode: ComposeMode, m: Message | null): Body {
  const signature = mode === 'new' || settings.values.signReplies ? signatureHtml(app.account(accountId)?.signature ?? '') : '';
  if (!m) return normalize(`<p></p>${signature}`);
  const who = m.from[0] ? addrName(m.from[0]) : 'alguien';
  const intro =
    mode === 'forward'
      ? ['---------- Mensaje reenviado ----------', `De: ${list(m.from)}`, `Fecha: ${fullTime(m.date)}`, `Asunto: ${m.subject}`, `Para: ${list(m.to)}`, '']
      : [`El ${fullTime(m.date)}, ${who} escribió:`];
  const q = quoted(mode === 'forward' ? 'forward' : 'reply', intro, m.html, bodyOf(m));
  return normalize(`<p></p>${signature}<p></p>${q.html}`, q.originals);
}

/** Lo que el redactor puede pedirle al editor que esté a la vista. */
export type EditorHandle = {
  focus: () => void;
  insertImage: (cid: string, alt: string, width: number) => void;
  removeImage: (cid: string) => void;
  setSignature: (signature: string) => void;
  ownText: () => string;
  replaceOwn: (text: string) => void;
};

const FIELDS = ['to', 'cc', 'bcc'] as const;

class ComposeState {
  draft = $state<Editing | null>(null);
  sending = $state(false);
  /** Se está abriendo un borrador, quizá descargando sus adjuntos. */
  opening = $state(false);
  error = $state<string | null>(null);
  /** Editor del redactor que está a la vista. */
  editor: EditorHandle | null = null;
  /** Mensajes que se han mandado enviar y aún no se sabe cómo han acabado. */
  #leaving = new Map<number, { draft: Editing; withdraw: () => void }>();
  /** Imágenes del texto ya leídas, por su nombre: dirección para enseñarlas. */
  #urls = new Map<string, Promise<string>>();
  #seq = 0;
  /** El aviso a la vista es de un guardado que falló: se quita cuando otro salga bien. */
  #saveFailed = false;
  /** Guardar, adjuntar, cerrar y enviar van de uno en uno y en orden. */
  #queue: Promise<unknown> = Promise.resolve();
  #saveTimer: ReturnType<typeof setTimeout> | undefined;
  #uploadTimer: ReturnType<typeof setTimeout> | undefined;

  /** Al pie del hilo abierto, ocupando el panel, o guardado mientras se mira otra cosa. */
  place = $derived.by((): 'none' | 'inline' | 'panel' | 'parked' => {
    const d = this.draft;
    if (!d) return 'none';
    if (d.threadKey !== null) return d.threadKey === app.openKey ? 'inline' : 'parked';
    return d.anchorKey === app.openKey ? 'panel' : 'parked';
  });

  /** Todo lo que se guarda salvo los adjuntos, para saber cuándo cambia. */
  signature = $derived(this.draft ? this.#signature(this.draft) : '');

  #run<T>(job: () => Promise<T>): Promise<T> {
    const done = this.#queue.then(job);
    this.#queue = done.catch(() => {});
    return done;
  }

  #signature(d: Editing): string {
    const chips = (c: Chip[]) => c.map((x) => x.email).join(',');
    return JSON.stringify([d.accountId, d.html, d.subject.trim(), ...FIELDS.map((f) => [chips(d[f]), d.pending[f].trim()])]);
  }
  #files(d: Editing): string {
    return d.files.map((f) => f.id).join(',');
  }
  #dirty(d: Editing): boolean {
    return this.#signature(d) !== d.baseline || this.#files(d) !== d.baseFiles;
  }
  #blank(d: Editing): boolean {
    return d.empty && !d.subject.trim() && !d.files.length && FIELDS.every((f) => !d[f].length && !d.pending[f].trim());
  }

  // ---------- Guardado ----------

  /** Lo escrito ha cambiado: se guarda cuando haya una pausa. */
  touch() {
    const d = this.draft;
    if (!d || this.sending || this.#signature(d) === (d.saved ?? d.baseline)) return;
    clearTimeout(this.#saveTimer);
    clearTimeout(this.#uploadTimer);
    this.#saveTimer = setTimeout(() => this.flush(), SAVE_MS);
  }

  /** Guarda ya lo que falte por guardar. */
  flush() {
    const d = this.draft;
    if (!d || this.sending) return;
    clearTimeout(this.#saveTimer);
    // Si falla, se cuenta en el redactor y se vuelve a intentar con el siguiente cambio.
    void this.#run(() => (this.draft === d ? this.#store(d) : Promise.resolve())).catch((e) => {
      if (this.draft !== d) return;
      this.error = `No se ha podido guardar el borrador: ${errorText(e)}`;
      this.#saveFailed = true;
    });
  }

  /** Guarda el borrador si ha cambiado. Con `force`, también si aún no se ha escrito nada. */
  async #store(d: Editing, force = false) {
    const now = this.#signature(d);
    if (d.draftId === null ? !force && now === d.baseline : now === (d.saved ?? d.baseline)) return;
    const plain = (f: FieldName): Address[] => [...d[f], ...parseAddresses(d.pending[f])].map(({ name, email }) => ({ name, email }));
    const input: DraftInput = { accountId: d.accountId, mode: d.mode, to: plain('to'), cc: plain('cc'), bcc: plain('bcc'), subject: d.subject.trim(), ...assemble(d), replyToMessageId: d.replyToMessageId };
    d.saving = true;
    try {
      d.draftId = await (await api()).saveDraft(d.draftId, input);
      d.saved = now;
      if (this.#saveFailed && this.draft === d) this.error = null;
      this.#saveFailed = false;
      this.#uploadLater(d);
    } finally {
      d.saving = false;
    }
  }

  #uploadLater(d: Editing) {
    clearTimeout(this.#uploadTimer);
    if (this.draft !== d || d.files.reduce((n, f) => n + f.size, 0) > UPLOAD_LIMIT) return;
    this.#uploadTimer = setTimeout(() => {
      // Es una comodidad: si falla, se subirá al cerrar.
      void this.#run(async () => {
        if (this.draft === d && d.draftId !== null && this.#dirty(d)) await (await api()).releaseDraft(d.draftId);
      }).catch(() => {});
    }, UPLOAD_MS);
  }

  // ---------- Abrir y cerrar ----------

  #open(d: Omit<Editing, 'id' | 'pending' | 'baseline' | 'baseFiles' | 'anchorKey' | 'showCc' | 'attaching' | 'saved' | 'saving'>): Editing {
    // Lo que hubiera a medias se queda en Borradores.
    if (this.draft) void this.close();
    const e: Editing = { ...d, id: ++this.#seq, pending: { to: '', cc: '', bcc: '' }, baseline: '', baseFiles: '', anchorKey: app.openKey, showCc: d.cc.length > 0 || d.bcc.length > 0, attaching: [], saved: null, saving: false };
    e.baseline = this.#signature(e);
    e.baseFiles = this.#files(e);
    this.error = null;
    this.draft = e;
    return this.draft;
  }

  /** Deja de enseñar el borrador; quien llama se ocupa de guardarlo o borrarlo. */
  #leave() {
    clearTimeout(this.#saveTimer);
    clearTimeout(this.#uploadTimer);
    this.draft = null;
    this.error = null;
  }

  /** Cierra el redactor y conserva lo escrito en Borradores. */
  async close() {
    const d = this.draft;
    if (!d || this.sending) return;
    this.#leave();
    try {
      const kept = await this.#run(async () => {
        const core = await api();
        const dirty = this.#dirty(d);
        if (d.fresh ? !dirty || this.#blank(d) : dirty && this.#blank(d)) {
          if (d.draftId !== null) await core.discardDraft(d.draftId);
          return false;
        }
        await this.#store(d);
        if (d.draftId === null) return false;
        await core.closeDraft(d.draftId);
        return dirty;
      });
      if (kept) app.say('Guardado en Borradores.');
      this.#tidy(d);
    } catch (e) {
      const why = `No se ha podido guardar el borrador: ${errorText(e)}`;
      // Lo escrito no se pierde: vuelve a la vista, salvo que ya se esté escribiendo otra cosa.
      if (this.draft) app.say(why, true);
      else {
        this.draft = d;
        this.error = why;
      }
    }
  }

  /** Borra lo que se estaba escribiendo, aquí y en el servidor. */
  discard() {
    const d = this.draft;
    if (!d || this.sending) return;
    const drop = () => {
      if (this.draft === d) this.#leave();
      this.#run(async () => {
        if (d.draftId !== null) await (await api()).discardDraft(d.draftId);
      }).then(
        () => this.#tidy(d),
        (e) => app.say(`No se ha podido borrar el borrador: ${errorText(e)}`, true),
      );
    };
    if (d.fresh && !this.#dirty(d)) drop();
    else ui.ask('¿Borrar este borrador?', 'Se borrará de este equipo y del servidor, y no se podrá recuperar.', 'Borrar el borrador', drop);
  }

  /** Pone al día la lista tras cambiar los borradores. */
  #tidy(d: Editing) {
    if (d.draftId === null) return;
    void app.refresh(d.accountId).then(() => {
      // La conversación que solo tenía ese borrador puede haber desaparecido.
      if (app.openKey !== null && !app.openThread && !this.draft) app.closeThread();
    });
  }

  /** Verdadero si un mensaje de la carpeta de borradores es el que se está escribiendo. */
  isEditing(m: Message): boolean {
    const d = this.draft;
    return !!d && m.flags.draft && (m.id === d.messageId || (m.draftId !== null && m.draftId === d.draftId));
  }

  /** Sigue escribiendo un borrador del hilo abierto. */
  edit(m: Message) {
    if (this.isEditing(m)) return this.resume();
    // Está esperando para salir: seguir escribiéndolo es deshacer el envío.
    if (m.draftId !== null && app.outgoing.has(m.draftId)) return void this.#unsend(m.draftId);
    const key = app.openKey;
    // Con más mensajes en el hilo se escribe entre ellos; si está solo, ocupa el panel.
    const alone = app.messages.every((x) => x.id === m.id);
    return this.#reopen(async () => (await api()).openDraft(m.id), m.id, () => app.openKey === key, alone ? null : key);
  }

  /** Sigue escribiendo un borrador que solo está en este equipo. */
  editLocal(s: SavedDraft) {
    if (this.draft?.draftId === s.id) return this.resume();
    app.closeThread();
    app.cursorKey = null;
    return this.#reopen(async () => (await api()).resumeDraft(s.id), null, () => app.openKey === null, null);
  }

  async #reopen(load: () => Promise<SavedDraft>, messageId: number | null, stillThere: () => boolean, key: string | null) {
    if (this.sending || this.opening) return;
    this.opening = true;
    try {
      if (this.draft) await this.close();
      const s = await this.#run(load);
      if (!stillThere() || this.draft) {
        // Mientras se abría se ha pasado a otra cosa.
        await (await api()).closeDraft(s.id);
        return;
      }
      const to = s.to.map(toChip);
      this.#open({
        mode: s.mode,
        accountId: s.accountId,
        to,
        cc: s.cc.map(toChip),
        bcc: s.bcc.map(toChip),
        subject: s.subject,
        ...disassemble(s.html, s.text),
        files: s.files,
        replyToMessageId: null,
        threadKey: key,
        draftId: s.id,
        messageId,
        fresh: false,
        foreign: s.foreign,
        about: s.mode === 'reply' ? s.to.map(addrName).join(', ') || null : null,
      });
    } catch (e) {
      app.say(`No se ha podido abrir el borrador: ${errorText(e)}`, true);
    } finally {
      this.opening = false;
    }
  }

  /** Si ya se está escribiendo justo eso a la vista, lleva el foco allí en vez de empezar otro. */
  #resume(mode: ComposeMode): boolean {
    if (this.draft?.mode !== mode || (this.place !== 'inline' && this.place !== 'panel')) return false;
    const box = document.querySelector('.composer');
    if (box && !box.contains(document.activeElement)) this.editor?.focus();
    return true;
  }

  /** Mensaje nuevo desde la cuenta de la carpeta actual (o la primera). */
  startNew() {
    if (this.sending || this.opening || this.#resume('new')) return;
    const v = app.view;
    const accountId = (v.kind === 'folder' && v.accountId) || app.openThread?.accountId || app.accounts[0]?.id;
    if (!accountId) return;
    this.#open({ mode: 'new', accountId, to: [], cc: [], bcc: [], subject: '', ...startBody(accountId, 'new', null), files: [], replyToMessageId: null, threadKey: null, draftId: null, messageId: null, fresh: true, foreign: false, about: null });
  }

  /** Mensaje nuevo con lo que traía un enlace de correo. */
  startWith(r: Extract<AppRequest, { kind: 'compose' }>) {
    const v = app.view;
    const accountId = (v.kind === 'folder' && v.accountId) || app.accounts[0]?.id;
    if (!accountId || this.sending || this.opening) return;
    const body = normalize(`${r.text ? linesHtml(r.text) : '<p></p>'}${signatureHtml(app.account(accountId)?.signature ?? '')}`);
    this.#open({ mode: 'new', accountId, to: r.to.map(toChip), cc: r.cc.map(toChip), bcc: r.bcc.map(toChip), subject: r.subject, ...body, files: [], replyToMessageId: null, threadKey: null, draftId: null, messageId: null, fresh: true, foreign: false, about: null });
  }

  /** Atiende lo que se haya pedido desde fuera de la ventana. */
  async attend() {
    if (!app.accounts.length) return;
    for (const r of await (await api()).takeRequests().catch(() => [])) {
      if (r.kind === 'compose') this.startWith(r);
      else await app.reveal(r.accountId, r.folderId, r.threadId);
    }
  }

  /** Responde o reenvía un mensaje del hilo abierto. */
  respond(mode: Exclude<ComposeMode, 'new'>, t: Thread, m: Message) {
    if (this.sending || this.opening) return;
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
    const d = this.#open({
      mode,
      accountId: t.accountId,
      to: to.map(toChip),
      cc: cc.map(toChip),
      bcc: [],
      subject: prefixed(m.subject || t.subject, mode === 'forward' ? 'Fwd' : 'Re'),
      ...startBody(t.accountId, mode, m),
      files: [],
      replyToMessageId: mode === 'forward' ? null : m.id,
      threadKey: threadKey(t),
      draftId: null,
      messageId: null,
      fresh: true,
      foreign: false,
      about: mode === 'forward' ? null : to.map(addrName).join(', ') || null,
    });
    const files = m.attachments.filter((a) => mode === 'forward' || a.inline);
    // Las imágenes del texto también vienen, pero no se anuncian: se ven en la cita.
    if (files.length) void this.#attachOriginals(d, m.id, mode !== 'forward', files.filter((f) => !f.inline).map((f) => f.filename ?? 'Adjunto sin nombre'));
  }

  /** Responde o reenvía el último mensaje del hilo abierto (atajos y barra de la lectura). */
  respondLast(mode: Exclude<ComposeMode, 'new'>) {
    if (this.#resume(mode)) return;
    const t = app.openThread;
    const m = app.messages.filter((x) => !x.flags.draft).pop();
    if (t && m && !app.messagesLoading) this.respond(mode, t, m);
  }

  /** Pone ese texto como lo escrito en el borrador abierto, en cuanto su editor esté a la vista. */
  async fill(text: string) {
    for (let i = 0; i < 120 && !this.editor; i++) await new Promise((r) => setTimeout(r, 25));
    this.editor?.replaceOwn(text);
  }

  // ---------- Adjuntos ----------

  /** Añade ficheros elegidos, soltados o pegados. */
  attach(files: File[]) {
    const d = this.draft;
    if (!d || this.sending || !files.length) return;
    this.error = null;
    for (const file of files) {
      d.attaching.push(file.name);
      void this.#run(async () => {
        if (d.files.reduce((n, f) => n + f.size, file.size) > FILES_LIMIT) throw 'los adjuntos de un mensaje no pueden pasar de 25 MB en total';
        await this.#store(d, true);
        if (d.draftId === null) return;
        d.files.push(await (await api()).attachFile(d.draftId, file));
        this.#uploadLater(d);
      })
        .catch((e) => (this.error = `No se ha podido adjuntar «${file.name}»: ${errorText(e)}`))
        .finally(() => this.#attached(d, [file.name]));
    }
  }

  /** Pone imágenes dentro del texto. Se ven enseguida, mientras se guardan. */
  async insertImages(files: File[]) {
    const d = this.draft;
    if (!d || this.sending) return;
    this.error = null;
    this.attach(files.filter((f) => !RASTER.includes(f.type)));
    for (const file of files.filter((f) => RASTER.includes(f.type))) {
      const cid = `${crypto.randomUUID()}@cuelebre`;
      const size = await createImageBitmap(file).catch(() => null);
      const width = Math.min(size?.width ?? IMAGE_WIDTH, IMAGE_WIDTH);
      size?.close();
      if (this.draft !== d || !this.editor) return;
      this.#urls.set(cid, Promise.resolve(URL.createObjectURL(file)));
      this.editor.insertImage(cid, file.name.replace(/\.[^.]*$/, ''), width);
      void this.#run(async () => {
        if (d.files.reduce((n, f) => n + f.size, file.size) > FILES_LIMIT) throw 'los adjuntos de un mensaje no pueden pasar de 25 MB en total';
        await this.#store(d, true);
        if (d.draftId === null) return;
        d.files.push(await (await api()).attachFile(d.draftId, file, cid));
        this.#uploadLater(d);
      }).catch((e) => {
        this.error = `No se ha podido añadir la imagen «${file.name}»: ${errorText(e)}`;
        if (this.draft === d) this.editor?.removeImage(cid);
      });
    }
  }

  /** De dónde saca el editor las imágenes de un borrador. */
  imagesOf(d: Editing): ImageSource {
    const read = async (cid: string) => {
      // Puede estar guardándose todavía.
      await this.#queue;
      const file = d.files.find((f) => f.contentId === cid);
      if (!file || d.draftId === null || !RASTER.includes(file.contentType)) throw new Error('no está en el borrador');
      return { data: await (await api()).draftFileData(d.draftId, file.id), type: file.contentType };
    };
    return {
      url: (cid) => {
        let url = this.#urls.get(cid);
        if (!url) {
          url = read(cid).then((i) => URL.createObjectURL(new Blob([i.data], { type: i.type })));
          this.#urls.set(cid, url);
          url.catch(() => this.#urls.delete(cid));
        }
        return url;
      },
      inline: (html) => inlineImages(html, read),
    };
  }

  /** Lo que ha cambiado en el editor. */
  write(d: Editing, body: Body) {
    Object.assign(d, body);
  }

  /** Al cambiar de remitente cambia también la firma. */
  changeAccount(accountId: string) {
    const d = this.draft;
    if (!d) return;
    const before = app.account(d.accountId)?.signature ?? '';
    d.accountId = accountId;
    const signature = app.account(accountId)?.signature ?? '';
    if (signature !== before) this.editor?.setSignature(signature);
  }

  async #attachOriginals(d: Editing, messageId: number, imagesOnly: boolean, names: string[]) {
    d.attaching.push(...names);
    try {
      await this.#run(async () => {
        await this.#store(d, true);
        if (d.draftId === null) return;
        const added = await (await api()).attachFromMessage(d.draftId, messageId, imagesOnly);
        d.files.push(...added);
        // Vienen con el reenvío: por sí solos no son algo que se haya escrito.
        d.baseFiles = this.#files(d);
      });
    } catch (e) {
      if (this.draft === d) this.error = `No se han podido añadir ${imagesOnly ? 'las imágenes' : 'los adjuntos'} del mensaje original: ${errorText(e)}`;
    } finally {
      this.#attached(d, names);
    }
  }

  #attached(d: Editing, names: string[]) {
    for (const name of names) {
      const i = d.attaching.indexOf(name);
      if (i !== -1) d.attaching.splice(i, 1);
    }
  }

  detach(file: DraftFile) {
    const d = this.draft;
    if (!d || this.sending) return;
    this.error = null;
    void this.#run(async () => {
      if (d.draftId !== null) await (await api()).detachFile(d.draftId, file.id);
      d.files = d.files.filter((f) => f.id !== file.id);
      this.#uploadLater(d);
    }).catch((e) => (this.error = `No se ha podido quitar «${file.filename}»: ${errorText(e)}`));
  }

  // ---------- Direcciones ----------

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

  /** Pone en un campo a una persona sugerida, en lugar de lo que se estaba escribiendo. */
  pick(field: FieldName, a: Address) {
    const d = this.draft;
    if (!d) return;
    d.pending[field] = '';
    if (!d[field].some((c) => same(c.email, a.email))) d[field].push(toChip(a));
    this.error = null;
  }

  // ---------- Envío ----------

  async send() {
    const d = this.draft;
    if (!d || this.sending) return;
    FIELDS.forEach((f) => this.commit(f));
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
    this.sending = true;
    this.error = null;
    clearTimeout(this.#saveTimer);
    clearTimeout(this.#uploadTimer);
    const delay = settings.values.undoSend;
    try {
      const id = await this.#run(async () => {
        // Un adjunto que estaba en camino ha podido fallar: no se envía sin él.
        if (this.error) return null;
        await this.#store(d, true);
        if (d.draftId === null) throw 'no se ha podido guardar el mensaje';
        // Se apunta antes de pedirlo: la respuesta puede llegar enseguida.
        this.#leaving.set(d.draftId, { draft: d, withdraw: () => {} });
        try {
          await (await api()).sendDraft(d.draftId, delay);
        } catch (e) {
          this.#leaving.delete(d.draftId);
          throw e;
        }
        return d.draftId;
      });
      if (id === null) return;
      if (this.draft === d) this.#leave();
      const leaving = this.#leaving.get(id);
      // Si ya se sabe cómo ha acabado, ya se ha contado.
      if (!leaving) return;
      app.outgoing.add(id);
      if (delay) leaving.withdraw = app.offerUndo(`Se enviará en ${delay} segundos.`, delay * 1000, () => this.#unsend(id));
      else app.say('Enviando…', false, 60_000);
    } catch (e) {
      // No se envió nada: el redactor sigue abierto con el texto intacto y el motivo a la vista.
      this.error = errorText(e);
    } finally {
      this.sending = false;
    }
  }

  /** Escucha cómo acaban los envíos. Devuelve cómo dejar de hacerlo. */
  listen(): () => void {
    const off = api().then((core) =>
      core.onSent((e) => {
        const gone = this.#leaving.get(e.draftId);
        gone?.withdraw();
        this.#leaving.delete(e.draftId);
        app.outgoing.delete(e.draftId);
        if (!e.error) {
          if (e.warning) app.say(`Mensaje enviado. ${e.warning}`, false, 9000);
          else app.say('Mensaje enviado.');
          void app.refresh(e.accountId);
          return;
        }
        const d = gone?.draft;
        // Si no se está escribiendo otra cosa, vuelve a la vista con el motivo, para corregirlo.
        if (d && !this.draft && !this.opening) return void this.#restore(d, `No se ha enviado: ${e.error}.`);
        app.say(`No se ha enviado${d?.subject.trim() ? ` «${d.subject.trim()}»` : ' el mensaje'}: ${e.error}. Está en Borradores.`, true, 15_000);
        void app.refresh(e.accountId);
      }),
    );
    const offRequests = api().then((core) => core.onRequest(() => void this.attend()));
    return () => {
      void off.then((stop) => stop());
      void offRequests.then((stop) => stop());
    };
  }

  async #restore(d: Editing, error: string | null) {
    try {
      if (d.draftId !== null) await this.#run(async () => (await api()).resumeDraft(d.draftId!));
    } catch (e) {
      return app.say(`${error ?? ''} Está en Borradores, pero no se ha podido abrir: ${errorText(e)}`, true, 15_000);
    }
    if (this.draft) {
      // Se ha empezado otra cosa mientras tanto.
      if (d.draftId !== null) await (await api()).closeDraft(d.draftId);
      return app.say(`${error ?? ''} El mensaje está en Borradores.`, true, 15_000);
    }
    this.draft = d;
    this.error = error;
    app.toast = null;
  }

  /** Deshace un envío que todavía espera y vuelve a abrir el mensaje. */
  async #unsend(id: number) {
    const gone = this.#leaving.get(id);
    if (!gone) return;
    try {
      if (!(await (await api()).cancelSend(id))) return app.say('Ya no se puede deshacer: el mensaje ha salido.', true);
      this.#leaving.delete(id);
      app.outgoing.delete(id);
      if (this.draft) {
        await (await api()).closeDraft(id);
        app.say('Envío deshecho. El mensaje está en Borradores.');
        await app.refresh(gone.draft.accountId);
        return;
      }
      this.draft = gone.draft;
      if (this.place === 'parked') this.resume();
      app.say('Envío deshecho.');
    } catch (e) {
      app.say(`No se ha podido deshacer el envío: ${errorText(e)}`, true);
    }
  }

  /** Aparta el redactor para leer la conversación que tapa. */
  park() {
    if (this.place === 'panel' && this.draft) this.draft.anchorKey = '';
  }

  /** Vuelve al borrador que quedó aparte al mirar otra conversación. */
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
