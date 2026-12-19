// Estado de la aplicación: cuentas, carpetas, lista visible, hilo abierto y acciones.
// La interfaz no guarda datos por su cuenta: pinta lo que devuelve el núcleo, aplica cada acción al momento
// (optimista) y recarga cuando llega el aviso de sincronización.
import { views } from './views.svelte';
import { ai } from './ai.svelte';
import { SvelteSet } from 'svelte/reactivity';
import { api, errorText, type FoundEvent, type NewMailAccount, type Account, type Address, type Attachment, type Backend, type Folder, type FolderRole, type Message, type SavedDraft, type SyncStatus, type Thread } from './api';
import { folderName, sortFolders } from './format';
import { SELF_HUE, threadHues } from './people';
import { settings } from './settings.svelte';
import { ui } from './ui.svelte';

export const PAGE = 50;
/** Lo que dura el aviso con «Deshacer»: algo menos de lo que el núcleo espera antes de enviar la orden (`UNDO_WINDOW`). */
const UNDO_MS = 8000;
/** Al recorrer la lista deprisa, los mensajes solo se cargan (y se marcan como leídos) donde uno se detiene este tiempo. */
const SETTLE_MS = 150;

export type View =
  /** `accountId` nulo: bandeja unificada de todas las cuentas. `folderId` nulo: la bandeja de entrada de la cuenta. */
  | { kind: 'folder'; accountId: string | null; folderId: number | null }
  | { kind: 'search'; query: string };

type Source = { accountId: string; folderId: number | null; offset: number; done: boolean };
type Toast = { text: string; bad: boolean; undo: boolean };
/** Una orden que se puede deshacer. `tasks` se resuelve cuando el núcleo la ha guardado. */
type TaskUndo = { accountId: string; tasks: Promise<number[]>; view: View; wasOpen: boolean; undone?: string };
type Undo = TaskUndo | { run: () => Promise<void> };

export const threadKey = (t: Pick<Thread, 'accountId' | 'id'>) => `${t.accountId}:${t.id}`;
const byDate = (a: Thread, b: Thread) => (b.lastDate ?? 0) - (a.lastDate ?? 0);

class AppState {
  /** Sube cada vez que la sincronización trae o cambia algo: quien dependa del correo se entera. */
  changes = $state(0);
  ready = $state(false);
  fatal = $state<string | null>(null);
  accounts = $state<Account[]>([]);
  folders = $state<Record<string, Folder[]>>({});
  status = $state<Record<string, SyncStatus>>({});

  view = $state<View>({ kind: 'folder', accountId: null, folderId: null });
  threads = $state<Thread[]>([]);
  loading = $state(false);
  loadingMore = $state(false);
  listError = $state<string | null>(null);
  /** Búsqueda en los servidores: cuántas cuentas faltan por responder y en cuáles ha fallado. `null` si no se está en unos resultados. */
  serverSearch = $state<{ left: number; errors: string[] } | null>(null);
  /** Fila con el cursor del teclado y conversación abierta en la lectura (claves de `threadKey`). */
  cursorKey = $state<string | null>(null);
  openKey = $state<string | null>(null);

  /** Borradores de todas las cuentas que aún no están en la carpeta del servidor. */
  localDrafts = $state<SavedDraft[]>([]);

  /** Borradores que están saliendo: ya no se ofrecen para seguir escribiéndolos. */
  outgoing = new SvelteSet<number>();

  messages = $state<Message[]>([]);
  messagesLoading = $state(false);
  messagesError = $state<string | null>(null);
  /** Mensajes desplegados y mensajes con las imágenes remotas permitidas (por id). */
  expanded = new SvelteSet<number>();
  /** El mensaje en el que está la lectura: lo siguen la línea temporal y la bandeja. */
  at = $state<number | null>(null);
  /** Petición de llevar la lectura a un mensaje; `n` cambia aunque se pida el mismo dos veces. */
  jump = $state<{ id: number; n: number; fast: boolean } | null>(null);
  /** Los mensajes que estaban sin leer al abrir el hilo: abrirlo los marca como leídos, pero siguen siendo lo nuevo. */
  fresh = new SvelteSet<number>();
  remoteImages = new SvelteSet<number>();

  personOpen = $state(false);
  paletteOpen = $state(false);
  toast = $state<Toast | null>(null);
  canAddGmail = $state(false);
  addingAccount = $state(false);
  addError = $state<string | null>(null);
  /** Cuenta recién añadida cuya primera sincronización se está explicando. */
  introId = $state<string | null>(null);
  /** Adjuntos en la vista rápida y cuál se está mirando. */
  quick = $state<{ message: Message; files: Attachment[]; at: number } | null>(null);

  #api!: Backend;
  #sources: Source[] = [];
  #listToken = 0;
  #serverToken = 0;
  #openToken = 0;
  #toastTimer: ReturnType<typeof setTimeout> | undefined;
  /** Lo que se puede deshacer, de lo más antiguo a lo más reciente. */
  #undos: Undo[] = [];
  /** Correos sueltos con una orden en marcha. */
  #leaving = new Set<number>();
  #refreshing = new Set<string>();
  #refreshAgain = new Set<string>();
  #sourcesLeft = $state(0);

  openThread = $derived(this.threads.find((t) => threadKey(t) === this.openKey) ?? null);
  cursorThread = $derived(this.threads.find((t) => threadKey(t) === this.cursorKey) ?? null);
  /** Sobre qué conversación actúan los atajos: la del cursor y, si no hay, la abierta. */
  activeThread = $derived(this.cursorThread ?? this.openThread);
  hasMore = $derived(this.view.kind === 'folder' && this.#sourcesLeft > 0);
  ownEmails = $derived(new Set(this.accounts.map((a) => a.email.toLowerCase())));

  /** Carpeta que se está mirando, si es una sola. */
  viewFolder = $derived.by(() => {
    const v = this.view;
    if (v.kind !== 'folder' || v.accountId === null) return null;
    return v.folderId === null ? this.roleFolder(v.accountId, 'inbox') : (this.folders[v.accountId]?.find((f) => f.id === v.folderId) ?? null);
  });

  /** Los que tocan en la lista que se está mirando. */
  shownDrafts = $derived(this.viewFolder?.role === 'drafts' ? this.localDrafts.filter((d) => d.accountId === this.viewFolder?.accountId && !this.outgoing.has(d.id)) : []);

  title = $derived.by(() => {
    const v = this.view;
    if (v.kind === 'search') return `Resultados de «${v.query}»`;
    if (v.accountId === null) return this.accounts.length > 1 ? 'Bandeja unificada' : 'Bandeja de entrada';
    return this.viewFolder ? folderName(this.viewFolder) : 'Bandeja de entrada';
  });

  /** No leídos en las bandejas de entrada de todas las cuentas. */
  inboxUnread = $derived(this.accounts.reduce((n, a) => n + (this.roleFolder(a.id, 'inbox')?.unread ?? 0), 0));

  // ---------- Arranque y avisos del núcleo ----------

  async start(): Promise<() => void> {
    let offSynced = () => {};
    let offStatus = () => {};
    let offFound = () => {};
    try {
      this.#api = await api();
      offSynced = await this.#api.onSynced((e) => {
        this.changes += 1;
        if (e.added || e.removed || e.flagsUpdated) void this.refresh(e.accountId);
      });
      offFound = await this.#api.onFound((e) => this.#onFound(e));
      offStatus = await this.#api.onSyncStatus((s) => {
        this.status[s.accountId] = s;
        // Un aviso con progreso significa que ya hay algo nuevo guardado que enseñar.
        if (s.progress) void this.#refreshSoon(s.accountId);
      });
      await settings.load().catch(() => {});
      this.canAddGmail = await this.#api.canAddGmailAccount().catch(() => false);
      await this.loadAccounts();
    } catch (e) {
      this.fatal = errorText(e);
    }
    this.ready = true;
    return () => {
      offSynced();
      offStatus();
      offFound();
      clearTimeout(this.#toastTimer);
    };
  }

  async loadAccounts() {
    this.accounts = await this.#api.listAccounts();
    const lists = await Promise.all(this.accounts.map((a) => this.#api.listFolders(a.id)));
    const folders: Record<string, Folder[]> = {};
    this.accounts.forEach((a, i) => (folders[a.id] = lists[i] ?? []));
    this.folders = folders;
    this.localDrafts = (await Promise.all(this.accounts.map((a) => this.#api.listLocalDrafts(a.id)))).flat();
    const status: Record<string, SyncStatus> = {};
    for (const s of await this.#api.syncStatus()) status[s.accountId] = s;
    this.status = status;
    const v = this.view;
    if (v.kind === 'folder' && v.accountId !== null && !this.accounts.some((a) => a.id === v.accountId)) {
      this.view = { kind: 'folder', accountId: null, folderId: null };
    }
    if (this.accounts.length) await this.loadList();
    else this.threads = [];
  }

  /** Tras una sincronización: carpetas y lista visible, sin perder selección ni posición. */
  async refresh(accountId: string) {
    if (!this.accounts.some((a) => a.id === accountId)) return;
    try {
      this.folders[accountId] = await this.#api.listFolders(accountId);
      const drafts = await this.#api.listLocalDrafts(accountId);
      this.localDrafts = [...this.localDrafts.filter((d) => d.accountId !== accountId), ...drafts];
      await this.loadList(true);
      const t = this.openThread;
      // Si se está abriendo, esa carga ya traerá lo nuevo.
      if (t && t.accountId === accountId && !this.messagesLoading) await this.#loadMessages(t, true);
    } catch (e) {
      this.say(errorText(e), true);
    }
  }

  /** Como `refresh`, pero como mucho una vez por segundo y sin solaparse: durante una descarga llegan muchos avisos. */
  async #refreshSoon(accountId: string) {
    if (this.#refreshing.has(accountId)) {
      this.#refreshAgain.add(accountId);
      return;
    }
    this.#refreshing.add(accountId);
    do {
      this.#refreshAgain.delete(accountId);
      await this.refresh(accountId);
      await new Promise((done) => setTimeout(done, 1000));
    } while (this.#refreshAgain.has(accountId));
    this.#refreshing.delete(accountId);
  }

  /** Texto corto del progreso de una cuenta, o nulo si no está trayendo mensajes. */
  progressText(accountId: string): string | null {
    const p = this.status[accountId]?.progress;
    if (!p) return null;
    if (p.folder === null) return 'Preparando las carpetas…';
    const f = this.folders[accountId]?.find((x) => x.path === p.folder);
    const n = (x: number) => x.toLocaleString('es-ES');
    return `${f ? folderName(f) : p.folder}: ${n(p.folderDone)} de ${n(p.folderTotal)} (carpeta ${p.folderNumber} de ${p.folderCount})`;
  }

  // ---------- Cuentas ----------

  async addGmail() {
    if (this.addingAccount) return;
    this.addingAccount = true;
    this.addError = null;
    try {
      await this.#added(await this.#api.addGmailAccount());
    } catch (e) {
      this.addError = errorText(e);
      if (this.accounts.length) this.say(this.addError, true);
    } finally {
      this.addingAccount = false;
    }
  }

  /** Enseña una cuenta recién añadida mientras llega su correo. */
  async #added(acc: Account) {
    await this.loadAccounts();
    void this.go({ kind: 'folder', accountId: this.accounts.length > 1 ? acc.id : null, folderId: null });
    this.introId = acc.id;
  }

  /** Añade una cuenta con contraseña. Devuelve el motivo si no se ha podido. */
  async addMail(account: NewMailAccount): Promise<string | null> {
    try {
      this.addError = null;
      await this.#added(await this.#api.addMailAccount(account));
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  async removeAccount(accountId: string) {
    const acc = this.accounts.find((a) => a.id === accountId);
    try {
      await this.#api.removeAccount(accountId);
      this.openKey = this.cursorKey = null;
      this.messages = [];
      await this.loadAccounts();
      if (acc) this.say(`Cuenta ${acc.email} quitada de este equipo.`);
    } catch (e) {
      this.say(errorText(e), true);
    }
  }

  askRemoveAccount(accountId: string) {
    const acc = this.account(accountId);
    if (!acc) return;
    ui.ask(
      `¿Quitar ${acc.email} de este equipo?`,
      'Se borran de este equipo el correo guardado de la cuenta y sus credenciales. En el servidor no se borra nada: puedes volver a añadirla cuando quieras.',
      'Quitar la cuenta',
      () => void this.removeAccount(accountId),
    );
  }

  /** Cambia el nombre del remitente y la firma de una cuenta. */
  async setIdentity(accountId: string, displayName: string, signature: string) {
    try {
      await this.#api.setAccountIdentity(accountId, displayName, signature);
      const acc = this.account(accountId);
      if (acc) Object.assign(acc, { displayName: displayName.trim(), signature });
    } catch (e) {
      this.say(`No se ha podido guardar el cambio de la cuenta: ${errorText(e)}`, true);
    }
  }

  // ---------- Carpetas ----------

  roleFolder(accountId: string, role: FolderRole): Folder | null {
    return this.folders[accountId]?.find((f) => f.role === role) ?? null;
  }
  sortedFolders(accountId: string): Folder[] {
    return sortFolders([...(this.folders[accountId] ?? [])]);
  }
  accountIndex(accountId: string): number {
    return this.accounts.findIndex((a) => a.id === accountId);
  }
  account(accountId: string): Account | null {
    return this.accounts.find((a) => a.id === accountId) ?? null;
  }
  isSelf(a: Address): boolean {
    return this.ownEmails.has(a.email.toLowerCase());
  }
  /** El color de cada persona del hilo abierto: el mismo en la lectura, la bandeja y la línea temporal. */
  #hues = $derived(threadHues(this.messages, (a) => this.isSelf(a)));
  hue(email: string | undefined): number {
    return this.#hues.get((email ?? '').toLowerCase()) ?? SELF_HUE;
  }
  /** Lleva la lectura a un mensaje del hilo abierto y, salvo que se diga otra cosa, lo despliega. */
  goMessage(id: number, open = true, fast = false) {
    if (!this.messages.some((m) => m.id === id)) return;
    if (open) this.expanded.add(id);
    this.at = id;
    this.jump = { id, n: (this.jump?.n ?? 0) + 1, fast };
  }

  // ---------- Lista ----------

  go(view: View): Promise<void> {
    views.screen = null;
    this.#leaveSearch();
    this.view = view;
    this.closeThread();
    this.cursorKey = null;
    this.messagesError = null;
    return this.loadList();
  }

  #makeSources(): Source[] {
    const v = this.view;
    if (v.kind !== 'folder') return [];
    const ids = v.accountId === null ? this.accounts.map((a) => a.id) : [v.accountId];
    return ids.map((accountId) => ({
      accountId,
      // En la bandeja (unificada o de una cuenta) se pide la carpeta con papel de entrada; si la cuenta no la tiene, todo.
      folderId: v.folderId ?? this.roleFolder(accountId, 'inbox')?.id ?? null,
      offset: 0,
      done: false,
    }));
  }

  /** Carga la lista visible. Con `keep`, vuelve a pedir lo ya cargado sin tocar selección ni desplazamiento. */
  async loadList(keep = false) {
    const token = ++this.#listToken;
    const v = this.view;
    if (!keep) {
      this.loading = true;
      this.threads = [];
    }
    this.listError = null;
    try {
      let next: Thread[];
      if (v.kind === 'search') {
        next = await this.search(v.query, PAGE);
        if (token !== this.#listToken) return;
        this.#sources = [];
        if (!keep) this.#askServers(v.query);
        // Lo encontrado por significado tarda algo más: llega después y reordena la lista.
        void this.searchMeaning(v.query, PAGE).then((better) => {
          if (better && token === this.#listToken) this.threads = better;
        });
      } else {
        const sources = this.#makeSources();
        const prev = keep ? this.#sources : [];
        const pages = await Promise.all(
          sources.map((s) => {
            const had = prev.find((p) => p.accountId === s.accountId && p.folderId === s.folderId)?.offset ?? 0;
            return this.#api.listThreads(s.accountId, s.folderId, Math.max(PAGE, had), 0);
          }),
        );
        if (token !== this.#listToken) return;
        sources.forEach((s, i) => {
          const n = pages[i]?.length ?? 0;
          s.offset = n;
          s.done = n < PAGE;
        });
        this.#sources = sources;
        next = pages.flat().sort(byDate);
      }
      this.threads = next;
      this.#sourcesLeft = this.#sources.filter((s) => !s.done).length;
    } catch (e) {
      if (token !== this.#listToken) return;
      this.listError = errorText(e);
    } finally {
      if (token === this.#listToken) this.loading = false;
    }
  }

  async loadMore() {
    if (this.loading || this.loadingMore || !this.hasMore) return;
    const token = this.#listToken;
    this.loadingMore = true;
    try {
      const open = this.#sources.filter((s) => !s.done);
      const pages = await Promise.all(open.map((s) => this.#api.listThreads(s.accountId, s.folderId, PAGE, s.offset)));
      if (token !== this.#listToken) return;
      open.forEach((s, i) => {
        const n = pages[i]?.length ?? 0;
        s.offset += n;
        s.done = n < PAGE;
      });
      const seen = new Set(this.threads.map(threadKey));
      this.threads = [...this.threads, ...pages.flat().filter((t) => !seen.has(threadKey(t)))].sort(byDate);
      this.#sourcesLeft = this.#sources.filter((s) => !s.done).length;
    } catch (e) {
      this.say(errorText(e), true);
    } finally {
      this.loadingMore = false;
    }
  }

  /** Cuentas en las que se busca: la que se está mirando o, en la bandeja unificada y en los resultados, todas. */
  #searched(): string[] {
    const v = this.view;
    return v.kind === 'folder' && v.accountId !== null ? [v.accountId] : this.accounts.map((a) => a.id);
  }

  /** Pide a los servidores lo que cumpla la consulta y no esté guardado. Lo que traigan aparece en la lista. */
  #askServers(query: string) {
    const token = ++this.#serverToken;
    const ids = this.#searched();
    this.serverSearch = { left: ids.length, errors: [] };
    this.#api.searchServer(ids, query, token).catch(() => {
      if (token === this.#serverToken) this.serverSearch = null;
    });
  }

  #onFound(e: FoundEvent) {
    const s = this.serverSearch;
    if (e.token !== this.#serverToken || !s || this.view.kind !== 'search') return;
    if (e.added) void this.loadList(true);
    if (e.error) s.errors.push(this.account(e.accountId)?.email ?? e.accountId);
    if (e.done) s.left = Math.max(0, s.left - 1);
  }

  /** Deja de buscar en los servidores al salir de los resultados. */
  #leaveSearch() {
    if (!this.serverSearch) return;
    this.#serverToken++;
    this.serverSearch = null;
    void this.#api.cancelSearch().catch(() => {});
  }

  /** Busca en la cuenta que se está mirando o, en la bandeja unificada, en todas. */
  async search(query: string, limit: number): Promise<Thread[]> {
    const ids = this.#searched();
    const pages = await Promise.all(ids.map((id) => this.#api.searchThreads(id, query, limit)));
    return pages.flat().sort(byDate).slice(0, limit);
  }

  /**
   * La misma búsqueda, sumando lo que se parece a lo buscado aunque no comparta palabras. Lo más pertinente primero.
   * Nulo si ninguna de las cuentas en las que se busca está indexada, o si falla: entonces vale la búsqueda por palabras.
   */
  async searchMeaning(query: string, limit: number): Promise<Thread[] | null> {
    const ids = this.#searched();
    const indexed = ai.config?.embed ? ai.config.indexedAccounts : [];
    if (!ids.some((id) => indexed.includes(id))) return null;
    try {
      const pages = await Promise.all(ids.map((id) => (indexed.includes(id) ? this.#api.searchHybrid(id, query, limit) : this.#api.searchThreads(id, query, limit))));
      // Cada cuenta trae su orden: se alternan para no perderlo.
      const out: Thread[] = [];
      for (let i = 0; out.length < limit && pages.some((p) => i < p.length); i++) for (const p of pages) {
          const t = p[i];
          if (t) out.push(t);
        }
      return out.slice(0, limit);
    } catch {
      return null;
    }
  }

  /** Otras conversaciones con una persona (para la ficha). */
  async threadsWith(accountId: string, email: string): Promise<Thread[]> {
    return this.#api.searchThreads(accountId, email, 8);
  }

  /** Abre una conversación desde fuera de la lista, por ejemplo al pulsar un aviso. */
  async reveal(accountId: string, folderId: number, threadId: number) {
    const find = () => this.threads.find((t) => t.accountId === accountId && t.id === threadId);
    if (!find()) await this.go({ kind: 'folder', accountId, folderId });
    const t = find();
    if (t) await this.open(t);
  }

  /** Abre una conversación de la que solo se sabe el número: la busca entre lo cargado o pregunta dónde está. */
  async revealThread(threadId: number) {
    views.screen = null;
    const loaded = this.threads.filter((t) => t.id === threadId);
    if (loaded.length === 1 && loaded[0]) return this.open(loaded[0]);
    try {
      const folderId = (await this.#api.getThread(threadId, null)).at(-1)?.folderId;
      const accountId = Object.keys(this.folders).find((id) => this.folders[id]?.some((f) => f.id === folderId));
      if (folderId === undefined || !accountId) throw new Error();
      await this.reveal(accountId, folderId, threadId);
    } catch {
      this.say('Esa conversación ya no está en este equipo.', true);
    }
  }

  /** Cuántos mensajes sin leer hay, para el icono de la aplicación. */
  showUnread(count: number) {
    void api().then((core) => core.setUnread(count)).catch(() => {});
  }

  /** Pasa a otra conversación de la lista y la abre. */
  moveCursor(delta: number) {
    const list = this.threads;
    if (!list.length) return;
    const from = this.cursorKey ?? this.openKey;
    const i = list.findIndex((t) => threadKey(t) === from);
    const next = list[Math.min(list.length - 1, Math.max(0, i === -1 ? 0 : i + delta))];
    if (next) void this.open(next, SETTLE_MS);
    if (i + delta >= list.length - 5) void this.loadMore();
  }

  // ---------- Lectura ----------

  /** Carpeta que se manda al núcleo junto al hilo, para que `folderId` y `uid` de cada mensaje sirvan en las acciones. */
  #contextFolder(t: Thread): number | null {
    const v = this.view;
    if (v.kind !== 'folder') return null;
    return v.folderId ?? this.roleFolder(t.accountId, 'inbox')?.id ?? null;
  }

  /** Abre una conversación. Con `settle`, espera ese tiempo antes de cargarla por si se pasa de largo. */
  async open(t: Thread, settle = 0) {
    const key = threadKey(t);
    this.cursorKey = key;
    if (this.openKey === key) return;
    this.quick = null;
    this.openKey = key;
    this.messages = [];
    this.expanded.clear();
    this.fresh.clear();
    this.at = null;
    this.jump = null;
    await this.#loadMessages(t, false, settle);
  }

  closeThread() {
    // Una carga a medias ya no debe mostrarse ni marcar nada como leído.
    this.#openToken++;
    this.messagesLoading = false;
    this.quick = null;
    this.openKey = null;
    this.messages = [];
  }

  async #loadMessages(t: Thread, keep: boolean, settle = 0) {
    const token = ++this.#openToken;
    if (!keep) this.messagesLoading = true;
    this.messagesError = null;
    try {
      if (settle) {
        await new Promise((done) => setTimeout(done, settle));
        if (token !== this.#openToken) return;
      }
      const msgs = await this.#api.getThread(t.id, this.#contextFolder(t));
      if (token !== this.#openToken) return;
      // Lo que llega nuevo con una sincronización (por ejemplo, tu respuesta recién enviada) se muestra desplegado.
      if (keep) {
        const had = new Set(this.messages.map((m) => m.id));
        for (const m of msgs) if (!had.has(m.id)) this.expanded.add(m.id);
      }
      this.messages = msgs;
      if (!keep) {
        const last = msgs[msgs.length - 1];
        if (last) this.expanded.add(last.id);
        // Lo que queda por leer también se abre: es a lo que has venido.
        for (const m of msgs) {
          if (m.flags.seen || m.flags.draft) continue;
          this.expanded.add(m.id);
          this.fresh.add(m.id);
        }
        // Abrir un hilo no leído lo marca como leído.
        if (settings.values.markRead && msgs.some((m) => !m.flags.seen)) void this.setSeen(t, true);
      }
    } catch (e) {
      if (token !== this.#openToken) return;
      this.messagesError = errorText(e);
    } finally {
      if (token === this.#openToken) this.messagesLoading = false;
    }
  }

  retryOpen() {
    const t = this.openThread;
    if (t) void this.#loadMessages(t, false);
  }

  // ---------- Acciones ----------

  async #messagesOf(t: Thread): Promise<Message[]> {
    if (threadKey(t) === this.openKey && this.messages.length) return this.messages;
    return this.#api.getThread(t.id, this.#contextFolder(t));
  }

  /** Lanza una orden por cada carpeta en la que haya mensajes afectados. */
  async #perFolder<T>(msgs: Message[], run: (folderId: number, uids: number[]) => Promise<T>): Promise<T[]> {
    const groups = new Map<number, number[]>();
    for (const m of msgs) groups.set(m.folderId, [...(groups.get(m.folderId) ?? []), m.uid]);
    return Promise.all([...groups].map(([folderId, uids]) => run(folderId, uids)));
  }

  #bumpUnread(accountId: string, msgs: Message[], delta: number) {
    for (const m of msgs) {
      const f = this.folders[accountId]?.find((x) => x.id === m.folderId);
      if (f) f.unread = Math.max(0, f.unread + delta);
    }
  }

  /** Si una orden falla, se cuenta el motivo y se vuelve a lo que diga el núcleo. */
  async #failed(e: unknown, accountId: string) {
    this.say(errorText(e), true);
    await this.refresh(accountId);
  }

  async setSeen(t: Thread, seen: boolean) {
    try {
      const msgs = await this.#messagesOf(t);
      // «No leído» marca solo el último mensaje, como hacen los demás clientes.
      const last = msgs[msgs.length - 1];
      const target = seen ? msgs.filter((m) => !m.flags.seen) : last && last.flags.seen ? [last] : [];
      if (!target.length) return;
      t.unreadCount = seen ? 0 : target.length;
      for (const m of target) m.flags.seen = seen;
      this.#bumpUnread(t.accountId, target, seen ? -1 : 1);
      await this.#perFolder(target, (folderId, uids) => this.#api.setMark(t.accountId, folderId, uids, 'seen', seen));
    } catch (e) {
      await this.#failed(e, t.accountId);
    }
  }

  async toggleSeen(t: Thread) {
    await this.setSeen(t, t.unreadCount > 0);
    if (t.unreadCount > 0 && threadKey(t) === this.openKey) this.closeThread();
  }

  async toggleFlag(t: Thread) {
    const flag = t.flaggedCount === 0;
    try {
      const msgs = await this.#messagesOf(t);
      const last = msgs[msgs.length - 1];
      const target = flag ? (last ? [last] : []) : msgs.filter((m) => m.flags.flagged);
      if (!target.length) return;
      t.flaggedCount = flag ? target.length : 0;
      for (const m of target) m.flags.flagged = flag;
      await this.#perFolder(target, (folderId, uids) => this.#api.setMark(t.accountId, folderId, uids, 'flagged', flag));
    } catch (e) {
      await this.#failed(e, t.accountId);
    }
  }

  /** Quita la conversación de la lista y pasa a la siguiente; si estaba abierta, abre esa. */
  #drop(t: Thread) {
    const key = threadKey(t);
    const i = this.threads.findIndex((x) => threadKey(x) === key);
    if (i === -1) return;
    const next = this.threads[i + 1] ?? this.threads[i - 1] ?? null;
    this.threads.splice(i, 1);
    if (this.cursorKey === key) this.cursorKey = next ? threadKey(next) : null;
    if (this.openKey === key) {
      this.closeThread();
      if (next) void this.open(next, SETTLE_MS);
    }
  }

  /**
   * Elimina una conversación aquí y en el servidor. Va a la papelera; si ya está en ella, o la cuenta no tiene,
   * se borra para siempre y antes se pregunta.
   */
  async trash(t: Thread) {
    try {
      const bin = this.roleFolder(t.accountId, 'trash');
      const from = this.#contextFolder(t);
      // Lo normal, mirando una carpeta que no es la papelera: sale de la lista ya y la orden va por detrás.
      if (bin && from !== null && from !== bin.id) {
        const run = (folderId: number, uids: number[]) => this.#api.trashMessages(t.accountId, folderId, uids);
        return await this.#takeSoon(t, (all) => all.filter((m) => m.folderId !== bin.id), 'Enviada a la papelera.', run);
      }
      const msgs = await this.#messagesOf(t);
      const outside = msgs.filter((m) => m.folderId !== bin?.id);
      if (bin && outside.length && this.#contextFolder(t) !== bin.id) return await this.#trashNow(t, outside, 'Enviada a la papelera.', true);
      const gone = bin ? msgs.filter((m) => m.folderId === bin.id) : msgs;
      if (!gone.length) return;
      const n = gone.length === 1 ? 'Se borrará 1 mensaje' : `Se borrarán ${gone.length} mensajes`;
      ui.ask(
        '¿Borrar la conversación para siempre?',
        `${n} de este equipo y del servidor, y no se podrá recuperar.${bin ? '' : ' Esta cuenta no tiene papelera.'}`,
        'Borrar para siempre',
        () => void this.#trashNow(t, gone, 'Borrada para siempre.', false),
      );
    } catch (e) {
      await this.#failed(e, t.accountId);
    }
  }

  async #trashNow(t: Thread, msgs: Message[], done: string, undoable: boolean) {
    await this.#take(t, msgs, done, undoable, (folderId, uids) => this.#api.trashMessages(t.accountId, folderId, uids));
  }

  /**
   * Como `#take`, pero sin esperar a nada: la conversación sale de la lista en el acto y, por detrás, se leen sus
   * mensajes y se manda la orden. Si algo falla se cuenta y la lista vuelve a lo que diga el núcleo.
   */
  async #takeSoon(t: Thread, pick: (msgs: Message[]) => Message[], done: string, run: (folderId: number, uids: number[]) => Promise<number>) {
    if (!this.threads.some((x) => threadKey(x) === threadKey(t))) return;
    const undo: TaskUndo = { accountId: t.accountId, tasks: Promise.resolve([]), view: this.view, wasOpen: this.openKey === threadKey(t) };
    // Antes de quitarla: si es la abierta, sus mensajes ya están aquí y al cerrarla se sueltan.
    const msgs = this.#messagesOf(t);
    this.#drop(t);
    undo.tasks = msgs.then((all) => {
      const target = pick(all);
      if (!target.length) throw 'No había nada que mover: la conversación ya no estaba en esta carpeta.';
      this.#bumpUnread(t.accountId, target.filter((m) => !m.flags.seen), -1);
      return this.#perFolder(target, run);
    });
    this.#undos.push(undo);
    this.say(done, false, UNDO_MS, true);
    try {
      await undo.tasks;
    } catch (e) {
      this.#undos = this.#undos.filter((u) => u !== undo);
      await this.#failed(e, t.accountId);
    }
  }

  /** Quita una conversación de donde está y, si tiene vuelta atrás, ofrece deshacerlo. */
  async #take(t: Thread, msgs: Message[], done: string, undoable: boolean, run: (folderId: number, uids: number[]) => Promise<number>) {
    // Dos pulsaciones muy seguidas no deben mandar la misma orden dos veces.
    if (!this.threads.some((x) => threadKey(x) === threadKey(t))) return;
    const undo: TaskUndo = { accountId: t.accountId, tasks: Promise.resolve([]), view: this.view, wasOpen: this.openKey === threadKey(t) };
    try {
      this.#bumpUnread(t.accountId, msgs.filter((m) => !m.flags.seen), -1);
      this.#drop(t);
      undo.tasks = this.#perFolder(msgs, run);
      // Se apunta ya: un ⌘Z muy rápido tiene que deshacer esto y no lo anterior.
      if (undoable) this.#undos.push(undo);
      await undo.tasks;
      // Si se ha deshecho mientras se guardaba, ya hay otro aviso.
      if (!undoable) this.say(done);
      else if (this.#undos.includes(undo)) this.say(done, false, UNDO_MS, true);
    } catch (e) {
      this.#undos = this.#undos.filter((u) => u !== undo);
      await this.#failed(e, t.accountId);
    }
  }

  // ---------- Un solo correo de la conversación abierta ----------

  canArchiveMessage(t: Thread, m: Message): boolean {
    const dest = this.archiveFolder(t.accountId);
    const from = this.#contextFolder(t);
    return !!dest && m.folderId !== dest.id && (from === null || m.folderId === from);
  }

  /**
   * Archiva un solo correo: sale de la carpeta que se está mirando, pero sigue en la conversación, que se lee entera
   * esté donde esté cada mensaje. Si es lo único del hilo que queda en la carpeta, se archiva la conversación.
   */
  async archiveMessage(t: Thread, m: Message) {
    const dest = this.archiveFolder(t.accountId);
    if (!dest) return this.say('Esta cuenta no tiene carpeta de archivo.', true);
    const here = this.messages.filter((x) => !x.flags.draft && this.canArchiveMessage(t, x));
    if (here.length <= 1) return this.archive(t);
    await this.#takeOne(t, m, 'Archivado. Sigue en la conversación, pero ya no en esta carpeta.', false, true, (folderId, uids) => this.#api.moveMessages(t.accountId, folderId, uids, dest.id));
  }

  /** Elimina un solo correo. Si es el único del hilo, se elimina la conversación. */
  async trashMessage(t: Thread, m: Message) {
    if (!this.messages.some((x) => !x.flags.draft && x.id !== m.id)) return this.trash(t);
    const bin = this.roleFolder(t.accountId, 'trash');
    const run = (folderId: number, uids: number[]) => this.#api.trashMessages(t.accountId, folderId, uids);
    if (bin && m.folderId !== bin.id) return this.#takeOne(t, m, 'Correo enviado a la papelera.', true, true, run);
    ui.ask(
      '¿Borrar este correo para siempre?',
      `Se borrará de este equipo y del servidor, y no se podrá recuperar.${bin ? '' : ' Esta cuenta no tiene papelera.'}`,
      'Borrar para siempre',
      () => void this.#takeOne(t, m, 'Correo borrado para siempre.', true, false, run),
    );
  }

  /** Saca un correo de donde está sin cerrar la conversación. Con `gone`, deja de verse en ella. */
  async #takeOne(t: Thread, m: Message, done: string, gone: boolean, undoable: boolean, run: (folderId: number, uids: number[]) => Promise<number>) {
    // Dos pulsaciones muy seguidas no deben mandar la misma orden dos veces.
    if (this.#leaving.has(m.id) || !this.messages.some((x) => x.id === m.id)) return;
    this.#leaving.add(m.id);
    const undo: TaskUndo = { accountId: t.accountId, tasks: Promise.resolve([]), view: this.view, wasOpen: true, undone: 'Deshecho. El correo vuelve a estar donde estaba.' };
    try {
      if (!m.flags.seen) {
        this.#bumpUnread(t.accountId, [m], -1);
        t.unreadCount = Math.max(0, t.unreadCount - 1);
      }
      this.expanded.delete(m.id);
      if (gone) {
        this.messages = this.messages.filter((x) => x.id !== m.id);
        if (this.at === m.id) this.at = null;
      }
      undo.tasks = this.#perFolder([m], run);
      if (undoable) this.#undos.push(undo);
      await undo.tasks;
      // La fila de la bandeja y el resto del hilo se vuelven a leer: han cambiado la cuenta y el extracto.
      await this.refresh(t.accountId);
      if (!undoable) this.say(done);
      else if (this.#undos.includes(undo)) this.say(done, false, UNDO_MS, true);
    } catch (e) {
      this.#undos = this.#undos.filter((u) => u !== undo);
      await this.#failed(e, t.accountId);
    } finally {
      this.#leaving.delete(m.id);
    }
  }

  /** Deja sin leer un correo y lo que llegó después, y cierra el hilo: abierto, se volvería a marcar como leído. */
  async unreadFrom(t: Thread, m: Message) {
    try {
      const since = m.date ?? 0;
      const target = this.messages.filter((x) => !x.flags.draft && x.flags.seen && (x.id === m.id || ((x.date ?? 0) >= since && !(x.from[0] && this.isSelf(x.from[0])))));
      if (threadKey(t) === this.openKey) this.closeThread();
      if (!target.length) return;
      t.unreadCount += target.length;
      for (const x of target) x.flags.seen = false;
      this.#bumpUnread(t.accountId, target, 1);
      await this.#perFolder(target, (folderId, uids) => this.#api.setMark(t.accountId, folderId, uids, 'seen', false));
    } catch (e) {
      await this.#failed(e, t.accountId);
    }
  }

  /** Deshace lo último que se archivó, movió o eliminó. Devuelve falso si no hay nada que deshacer. */
  undo(): boolean {
    const last = this.#undos.pop();
    if (last) void ('run' in last ? last.run() : this.#undo(last));
    return !!last;
  }

  /** Ofrece deshacer algo que no es una orden sobre mensajes. Devuelve cómo retirar la oferta. */
  offerUndo(text: string, ms: number, run: () => Promise<void>): () => void {
    const undo: Undo = { run };
    this.#undos.push(undo);
    this.say(text, false, ms, true);
    return () => {
      this.#undos = this.#undos.filter((u) => u !== undo);
    };
  }

  async #undo(u: TaskUndo) {
    try {
      const tasks = await u.tasks.catch(() => null);
      // La propia orden falló: ya se ha contado y no hay nada que deshacer.
      if (!tasks) return;
      const threads = await this.#api.undoTasks(u.accountId, tasks);
      if (!threads) {
        // Lo anterior salió antes todavía.
        this.#undos = [];
        return this.say('Ya no se puede deshacer: el cambio ya está en el servidor.', true);
      }
      await this.refresh(u.accountId);
      this.say(u.undone ?? 'Deshecho. La conversación vuelve a estar donde estaba.');
      // Se deja como estaba, salvo que ya se esté mirando otra cosa.
      const back = this.view === u.view ? this.threads.find((t) => t.accountId === u.accountId && threads.includes(t.id)) : undefined;
      if (!back) return;
      if (u.wasOpen) await this.open(back);
      else this.cursorKey = threadKey(back);
    } catch (e) {
      await this.#failed(e, u.accountId);
    }
  }

  /** Destino de «Archivar»: la carpeta con papel de archivo y, si no existe (Gmail), «Todo el correo». */
  archiveFolder(accountId: string): Folder | null {
    return this.roleFolder(accountId, 'archive') ?? this.roleFolder(accountId, 'all');
  }

  /** Carpetas a las que tiene sentido mover una conversación desde donde se está viendo. */
  moveTargets(t: Thread): Folder[] {
    const current = this.viewFolder?.id;
    return this.sortedFolders(t.accountId).filter((f) => f.id !== current && f.role !== 'flagged' && f.role !== 'important' && f.role !== 'drafts' && f.role !== 'sent');
  }

  canArchive(t: Thread): boolean {
    const dest = this.archiveFolder(t.accountId);
    return !!dest && dest.id !== this.#contextFolder(t);
  }

  async archive(t: Thread) {
    const dest = this.archiveFolder(t.accountId);
    if (!dest) return this.say('Esta cuenta no tiene carpeta de archivo.', true);
    await this.moveTo(t, dest, 'Archivada.');
  }

  async moveTo(t: Thread, dest: Folder, done = `Movida a ${folderName(dest)}.`) {
    try {
      const from = this.#contextFolder(t);
      const run = (folderId: number, uids: number[]) => this.#api.moveMessages(t.accountId, folderId, uids, dest.id);
      // Mirando una carpeta se sabe qué sale de ella sin leer antes el hilo: desaparece ya y la orden va por detrás.
      if (from !== null && from !== dest.id) return await this.#takeSoon(t, (all) => all.filter((m) => m.folderId === from), done, run);
      const msgs = await this.#messagesOf(t);
      // En una búsqueda se mueven todos los que no estén ya en el destino.
      const target = msgs.filter((m) => m.folderId !== dest.id && (from === null || m.folderId === from));
      if (!target.length) return this.say(`Ya está en ${folderName(dest)}.`);
      await this.#take(t, target, done, true, run);
    } catch (e) {
      await this.#failed(e, t.accountId);
    }
  }

  // ---------- Adjuntos ----------

  attachmentData(messageId: number, index: number): Promise<ArrayBuffer> {
    return this.#api.attachmentData(messageId, index);
  }

  async saveAttachments(messageId: number, files: Attachment[]) {
    try {
      const names: string[] = [];
      for (const f of files) names.push(await this.#api.saveAttachment(messageId, f.index));
      this.say(names.length === 1 ? `«${names[0]}» guardado en Descargas.` : `${names.length} adjuntos guardados en Descargas.`);
    } catch (e) {
      this.say(`No se ha podido guardar: ${errorText(e)}`, true);
    }
  }

  async openAttachment(messageId: number, f: Attachment) {
    try {
      await this.#api.openAttachment(messageId, f.index);
    } catch (e) {
      this.say(`No se ha podido abrir: ${errorText(e)}`, true);
    }
  }

  // ---------- Avisos ----------

  say(text: string, bad = false, ms = bad ? 7000 : 3200, undo = false) {
    clearTimeout(this.#toastTimer);
    this.toast = { text, bad, undo };
    this.#toastTimer = setTimeout(() => (this.toast = null), ms);
  }
}

export const app = new AppState();
