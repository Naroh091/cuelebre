// IA con las claves del usuario: qué hay configurado, peticiones en marcha y lo que se sabe de cada conversación.
import { api, errorText, type AiConfig, type AiConfirm, type AiEvent, type AiIndexStatus, type AiOptions, type AiTriage, type Backend } from './api';

export const CATEGORY: Record<AiTriage['category'], string> = {
  needs_reply: 'Pide respuesta',
  informative: 'Para leer',
  newsletter: 'Boletín',
  notification: 'Aviso',
  invoice: 'Factura',
};

/** Un trozo de respuesta: texto corrido o la cita de una conversación. */
export type Piece = { text: string } | { thread: number };

/** Separa las citas «[hilo 12]» del texto, para poder abrirlas. */
export function pieces(text: string): Piece[] {
  const out: Piece[] = [];
  let last = 0;
  for (const m of text.matchAll(/\[hilos? ([\d, y]+)\]/g)) {
    if (m.index > last) out.push({ text: text.slice(last, m.index) });
    for (const n of m[1]?.match(/\d+/g) ?? []) out.push({ thread: Number(n) });
    last = m.index + m[0].length;
  }
  if (last < text.length) out.push({ text: text.slice(last) });
  return out;
}

class AiState {
  config = $state<AiConfig | null>(null);
  /** Panel del asistente. */
  askOpen = $state(false);
  /** Lo que la IA ha dicho de cada conversación, por su número. */
  triage = $state<Record<number, AiTriage>>({});
  /** Cuánto hay indexado de cada cuenta, para buscar por significado. */
  index = $state<Record<string, AiIndexStatus>>({});
  /** Lo que el asistente quiere hacer y espera permiso. */
  confirms = $state<AiConfirm[]>([]);
  #token = 0;
  #listeners = new Map<number, (e: AiEvent) => void>();
  #api!: Backend;
  /** Se llama cuando hay clasificaciones nuevas. */
  onSorted: (() => void) | null = null;

  /** Hay un servicio y un modelo elegido para escribir. */
  ready = $derived(!!this.config?.capable && this.config.endpoints.some((e) => e.id === this.config?.capable?.endpoint));

  /** El usuario deja que el correo de esa cuenta vaya a la IA. */
  allows(accountId: string): boolean {
    return this.ready && !!this.config?.accounts.includes(accountId);
  }

  endpointName(id: string): string {
    return this.config?.endpoints.find((e) => e.id === id)?.name ?? 'un servicio que ya no está';
  }

  async start(): Promise<() => void> {
    this.#api = await api();
    const offs = await Promise.all([
      this.#api.onAi((e) => this.#listeners.get(e.token)?.(e)),
      this.#api.onAiConfirm((c) => (this.confirms = [...this.confirms, c])),
      this.#api.onTriage(() => this.onSorted?.()),
      this.#api.onIndex((s) => (this.index = { ...this.index, [s.accountId]: s })),
    ]);
    await this.load();
    void this.#api
      .aiIndexStatus()
      .then((all) => (this.index = Object.fromEntries(all.map((s) => [s.accountId, s]))))
      .catch(() => {});
    return () => offs.forEach((off) => off());
  }

  async load() {
    try {
      this.config = await this.#api.aiConfig();
    } catch {
      this.config = null;
    }
  }

  /** Pone al día el índice según lo configurado y vuelve a leer cómo va. */
  async reindex() {
    try {
      await this.#api.aiIndexNow();
      const all = await this.#api.aiIndexStatus();
      this.index = Object.fromEntries(all.map((s) => [s.accountId, s]));
    } catch {
      this.index = {};
    }
  }

  /** Guarda las opciones; devuelve el motivo si no se puede. */
  async save(change: Partial<AiOptions>): Promise<string | null> {
    if (!this.config) return 'La configuración no está cargada.';
    const { endpoints: _e, withKey: _k, ...options } = $state.snapshot({ ...this.config, ...change });
    try {
      await this.#api.aiSaveOptions(options);
      await this.load();
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  /**
   * Lanza una petición que va contando lo que escribe. `call` recibe el número con el que el núcleo avisa.
   * Devuelve cómo pararla y la promesa de su resultado.
   */
  run<T>(call: (b: Backend, token: number) => Promise<T>, onEvent: (e: AiEvent) => void): { stop: () => void; done: Promise<T> } {
    const token = ++this.#token;
    this.#listeners.set(token, onEvent);
    const done = call(this.#api, token).finally(() => {
      this.#listeners.delete(token);
      this.confirms = this.confirms.filter((c) => c.token !== token);
    });
    return { stop: () => void this.#api.aiCancel(token), done };
  }

  answer(c: AiConfirm, allow: boolean) {
    this.confirms = this.confirms.filter((x) => x.id !== c.id);
    void this.#api.aiConfirm(c.id, allow);
  }

  forget(chat: number) {
    return this.#api.aiForgetChat(chat).catch(() => {});
  }

  /** Trae lo que se sabe de esas conversaciones. */
  async learn(threadIds: number[]) {
    if (!this.config?.triage || !threadIds.length) return;
    try {
      const found = await this.#api.aiTriage(threadIds);
      const next = { ...this.triage };
      for (const t of found) next[t.threadId] = t;
      this.triage = next;
    } catch {
      // Sin clasificación la lista se ve igual que siempre.
    }
  }
}

export const ai = new AiState();
