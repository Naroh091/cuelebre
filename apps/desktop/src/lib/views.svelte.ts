// Las Views instaladas y la parte de la ventana que ocupan.
import { api, errorText, type Backend, type View, type ViewGrant, type ViewManifest } from './api';
import type { Template } from '../views/templates';

/** Lo que se ve en la zona de trabajo cuando no es el correo. */
export type ViewScreen = { kind: 'home' } | { kind: 'page'; id: number } | { kind: 'edit'; id: number | null; from?: Template };

/** Cada permiso, dicho para quien tiene que concederlo. `service` es el servicio de IA configurado. */
export function grantText(grant: ViewGrant, service: string): { name: string; about: string } {
  switch (grant) {
    case 'bodies':
      return { name: 'Leer el texto de tus correos', about: 'Sin esto solo ve quién escribe, cuándo y el asunto. Con esto, también lo que dicen los mensajes y sus adjuntos.' };
    case 'modify':
      return { name: 'Ordenar tu correo', about: 'Archivar, mover y marcar conversaciones, y dejar borradores. No puede enviar ni borrar nada.' };
    case 'ai':
      return { name: 'Usar tu modelo de IA', about: 'Le pasa texto al modelo que tienes configurado, y el gasto va a tu cuenta. Solo lee el correo de las cuentas que has permitido a la IA.' };
    case 'ai-remote':
      return { name: `Enviar ese texto a ${service || 'un servicio de fuera'}`, about: 'Hace falta si tu modelo no funciona en este equipo: lo que la View le pase, que puede ser correo tuyo, sale hacia ese servicio.' };
    case 'network':
      return { name: 'Conectarse a otros servidores', about: 'Todavía no está disponible: ninguna View tiene acceso a la red.' };
  }
}

/** Lo que el usuario puede conceder a una View con ese manifiesto. */
export function grantable(m: ViewManifest): ViewGrant[] {
  const out: ViewGrant[] = [];
  if (m.permissions.includes('bodies')) out.push('bodies');
  if (m.permissions.includes('modify')) out.push('modify');
  if (m.permissions.includes('ai')) out.push('ai', 'ai-remote');
  return out;
}

export const ORIGIN = (origin: string) => (origin === 'imported' ? 'De un fichero' : origin.startsWith('template:') ? 'De una plantilla' : 'Tuya');

class ViewsState {
  list = $state<View[]>([]);
  screen = $state<ViewScreen | null>(null);
  /** La View cuya hoja de permisos está abierta. */
  consent = $state<View | null>(null);
  /** El panel junto a la conversación, que se puede cerrar. */
  dockOpen = $state(localStorage.getItem('cuelebre.viewsDock') !== '0');
  #api!: Backend;
  #sources = new Map<string, string>();

  /** Las de página que siguen montadas, de la más antigua a la última abierta. */
  alive = $state<number[]>([]);
  /** Las que se están borrando: siguen en la lista, pero ya no se usan. */
  leaving = $state<number[]>([]);

  pages = $derived(this.list.filter((v) => v.manifest.placement === 'page' && !this.leaving.includes(v.id)));
  /** Las de panel que el usuario quiere ver junto a las conversaciones. */
  panels = $derived(this.list.filter((v) => v.manifest.placement === 'panel' && v.pinned && !this.leaving.includes(v.id)));

  async start() {
    this.#api = await api();
    await this.load();
  }

  async load() {
    try {
      this.list = await this.#api.viewsList();
    } catch {
      this.list = [];
    }
  }

  /** Deja montada una View de página. Se guardan pocas: cada una es un documento vivo. */
  keep(id: number) {
    if (this.alive.includes(id)) return;
    this.alive = [...this.alive, id].slice(-3);
  }

  get(id: number) {
    return this.list.find((v) => v.id === id);
  }

  /** El documento de una View en su versión vigente. */
  async source(v: View): Promise<string> {
    const key = `${v.id}:${v.revision}`;
    const known = this.#sources.get(key);
    if (known !== undefined) return known;
    const source = await this.#api.viewSource(v.id, null);
    this.#sources.set(key, source);
    return source;
  }

  #put(v: View) {
    this.list = this.list.some((x) => x.id === v.id) ? this.list.map((x) => (x.id === v.id ? v : x)) : [...this.list, v];
    return v;
  }

  /** Instala una View. Si pide permisos, abre la hoja para que el usuario decida. */
  async create(manifest: ViewManifest, source: string, template: string | null): Promise<View> {
    const v = this.#put(await this.#api.viewCreate($state.snapshot(manifest), source, template));
    if (grantable(v.manifest).length) this.consent = v;
    return v;
  }

  async update(id: number, manifest: ViewManifest, source: string, note: string): Promise<View> {
    const before = this.get(id);
    const v = this.#put(await this.#api.viewUpdate(id, $state.snapshot(manifest), source, note));
    // Si la versión nueva pide algo que no tenía, se pregunta.
    if (grantable(v.manifest).some((g) => g !== 'ai-remote' && !v.granted.includes(g) && !(before && grantable(before.manifest).includes(g)))) this.consent = v;
    return v;
  }

  async install(content: string): Promise<View> {
    const v = this.#put(await this.#api.viewImport(content));
    this.consent = v;
    return v;
  }

  async grant(id: number, grants: ViewGrant[]) {
    this.#put(await this.#api.viewGrant(id, grants));
  }

  async pin(v: View, pinned: boolean) {
    await this.#api.viewPin(v.id, pinned);
    await this.load();
  }

  async rename(v: View, name: string) {
    return this.update(v.id, { ...v.manifest, name }, await this.source(v), 'Cambio de nombre');
  }

  async duplicate(v: View) {
    return this.create({ ...v.manifest, name: `${v.manifest.name} (copia)` }, await this.source(v), null);
  }

  async remove(v: View) {
    if (this.leaving.includes(v.id)) return;
    // Deja de usarse al momento; el borrado sigue por detrás.
    this.leaving = [...this.leaving, v.id];
    this.alive = this.alive.filter((id) => id !== v.id);
    if (this.screen && 'id' in this.screen && this.screen.id === v.id) this.screen = { kind: 'home' };
    if (this.consent?.id === v.id) this.consent = null;
    try {
      await this.#api.viewDelete(v.id);
      this.list = this.list.filter((x) => x.id !== v.id);
    } finally {
      this.leaving = this.leaving.filter((id) => id !== v.id);
    }
    await this.load();
  }

  setBadge(id: number, badge: string | null) {
    this.list = this.list.map((v) => (v.id === id ? { ...v, badge } : v));
  }

  toggleDock(open: boolean) {
    this.dockOpen = open;
    localStorage.setItem('cuelebre.viewsDock', open ? '1' : '0');
  }

  /** Hace algo y devuelve el motivo si falla. */
  async attempt(work: () => Promise<unknown>): Promise<string | null> {
    try {
      await work();
      return null;
    } catch (e) {
      return errorText(e);
    }
  }
}

export const views = new ViewsState();
