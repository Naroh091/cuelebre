// Views de mentira para el navegador. Guardan en memoria y contestan a la API con los datos de ejemplo.
// `?views` trae dos instaladas; el constructor «escribe» siempre la misma View, primero con un fallo.
import type { Backend, View, ViewChatTurn, ViewGrant, ViewManifest, ViewPreview, ViewRevision } from './api';
import { emitAi } from './mockai';
import { mockCall, needs, type MockStore } from '../views/mockdata';
import { TEMPLATES } from '../views/templates';

type Part = Pick<
  Backend,
  'viewsList' | 'viewSource' | 'viewCreate' | 'viewUpdate' | 'viewGrant' | 'viewPin' | 'viewDelete' | 'viewRevisions' | 'viewRestore' | 'viewChat' | 'viewChatSave' | 'viewCall' | 'viewExport' | 'viewInspect' | 'viewImport' | 'viewBuild' | 'viewBuildForget' | 'viewPreviewReport' | 'onViewPreview'
>;
type Stored = View & { source: string; revisions: (ViewRevision & { source: string; manifest: ViewManifest })[]; store: MockStore; chat: ViewChatTurn[] };

const BUILT = `<style>.n{font-size:30px;font-weight:650}</style>
<h1>Sin leer</h1>
<div class="card"><div class="n" id="n">…</div><div class="muted">conversaciones esperan</div></div>
<script>
  cuelebre.search({ query: 'is:unread', limit: 50 }).then((found) => { document.getElementById('n').textContent = String(found.length); cuelebre.badge(found.length || ''); });
</script>`;

export function mockViews(): Part {
  const params = new URLSearchParams(location.search);
  const now = () => Math.floor(Date.now() / 1000);
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
  let nextId = 1;
  let nextRevision = 1;
  const views: Stored[] = [];
  const previews = new Set<(p: ViewPreview) => void>();
  const reports = new Map<number, (report: string) => void>();
  const grantable = (m: ViewManifest): ViewGrant[] => [...(m.permissions.includes('bodies') ? ['bodies' as const] : []), ...(m.permissions.includes('modify') ? ['modify' as const] : []), ...(m.permissions.includes('ai') ? ['ai' as const, 'ai-remote' as const] : [])];
  const check = (m: ViewManifest, source: string): ViewManifest => {
    if (!m.name.trim()) throw 'la View necesita un nombre';
    if (!source.trim()) throw 'la View está vacía';
    return { ...m, name: m.name.trim(), api: 1 };
  };
  const find = (id: number) => {
    const v = views.find((x) => x.id === id);
    if (!v) throw 'esa View ya no existe';
    return v;
  };
  const pub = ({ source: _s, revisions: _r, store: _d, ...v }: Stored): View => structuredClone(v);
  const add = (manifest: ViewManifest, source: string, origin: string): Stored => {
    const m = check(manifest, source);
    const revision = nextRevision++;
    const v: Stored = { id: nextId++, manifest: m, origin, granted: [], pinned: false, badge: null, createdAt: now(), updatedAt: now(), revision, source, revisions: [{ id: revision, at: now(), note: 'Primera versión', source, manifest: m }], store: new Map(), chat: [] };
    views.push(v);
    return v;
  };
  if (params.has('views')) {
    const a = add(TEMPLATES[0]!.manifest, TEMPLATES[0]!.source, 'template:resumen');
    a.pinned = true;
    const b = add(TEMPLATES[3]!.manifest, TEMPLATES[3]!.source, 'template:remitente');
    b.granted = ['bodies'];
    b.pinned = true;
  }
  const parse = (content: string) => {
    let data: { format?: string; version?: number; manifest?: Partial<ViewManifest> & { name: string }; source?: string };
    try {
      data = JSON.parse(content);
    } catch {
      throw 'ese fichero no es una View de Cuelebre';
    }
    if (data.format !== 'cuelebre-view' || !data.manifest || typeof data.source !== 'string') throw 'ese fichero no es una View de Cuelebre';
    return { manifest: check({ description: '', placement: 'page', permissions: [], hosts: [], api: 1, ...data.manifest }, data.source), source: data.source };
  };

  return {
    async viewsList() {
      return views.map(pub).sort((a, b) => Number(b.pinned) - Number(a.pinned) || a.id - b.id);
    },
    async viewSource(id, revision) {
      const v = find(id);
      return revision === null ? v.source : (v.revisions.find((r) => r.id === revision)?.source ?? v.source);
    },
    async viewCreate(manifest, source, template) {
      return pub(add(manifest, source, template ? `template:${template}` : 'own'));
    },
    async viewUpdate(id, manifest, source, note) {
      const v = find(id);
      v.manifest = check(manifest, source);
      v.source = source;
      v.granted = v.granted.filter((g) => grantable(v.manifest).includes(g));
      v.revision = nextRevision++;
      v.updatedAt = now();
      v.revisions.unshift({ id: v.revision, at: now(), note, source, manifest: v.manifest });
      return pub(v);
    },
    async viewGrant(id, grants) {
      const v = find(id);
      v.granted = grantable(v.manifest).filter((g) => grants.includes(g) && (g !== 'ai-remote' || grants.includes('ai')));
      return pub(v);
    },
    async viewPin(id, pinned) {
      find(id).pinned = pinned;
    },
    async viewDelete(id) {
      // Tarda un poco, como puede tardar la de verdad.
      await new Promise((done) => setTimeout(done, 900));
      const i = views.findIndex((v) => v.id === id);
      if (i >= 0) views.splice(i, 1);
    },
    async viewRevisions(id) {
      return find(id).revisions.map(({ id: rid, at, note }) => ({ id: rid, at, note }));
    },
    async viewChat(id) {
      return structuredClone(find(id).chat);
    },
    async viewChatSave(id, chat) {
      find(id).chat = structuredClone(chat);
    },
    async viewRestore(id, revision) {
      const v = find(id);
      const r = v.revisions.find((x) => x.id === revision);
      if (!r) throw 'esa versión ya no existe';
      return this.viewUpdate(id, r.manifest, r.source, 'Vuelta a una versión anterior');
    },
    async viewCall(id, method, p) {
      const v = find(id);
      const permission = needs(method);
      if (permission && !v.granted.includes(permission)) throw `sin permiso: la View no tiene el permiso «${permission}»`;
      const value = mockCall(method, (p ?? {}) as Record<string, unknown>, v.store);
      if (method === 'badge') v.badge = (value as { badge: string | null }).badge;
      if ((method === 'threads' || method === 'search') && !v.granted.includes('bodies')) return (value as Record<string, unknown>[]).map(({ snippet: _s, excerpt: _e, ...row }) => row);
      return value;
    },
    async viewExport(id) {
      return `${find(id).manifest.name}.cuelebre-view.json`;
    },
    async viewInspect(content) {
      return parse(content);
    },
    async viewImport(content) {
      const { manifest, source } = parse(content);
      return pub(add(manifest, source, 'imported'));
    },
    async viewBuild(_chat, ask, _current, limitMicros, token) {
      if (params.has('sinia')) throw 'La IA no está configurada. Añade un servicio en Preferencias › IA.';
      if (limitMicros <= 0) throw 'Se ha llegado al tope de gasto de esta sesión. Súbelo para seguir.';
      await wait(250);
      const manifest: ViewManifest = { name: 'Sin leer', description: 'Cuántas conversaciones esperan.', placement: 'page', permissions: [], hosts: [], api: 1 };
      const attempt = async (source: string, note: string) => {
        emitAi({ token, tool: 'write_view', label: 'Escribiendo y probando la View', done: false });
        const id = nextRevision++;
        const report = await new Promise<string>((resolve) => {
          reports.set(id, resolve);
          for (const h of previews) h({ token, id, manifest, source, note });
          setTimeout(() => resolve('No ha terminado de pintarse.'), 8000);
        });
        emitAi({ token, tool: 'write_view', done: true });
        return report;
      };
      // La primera vez falla, para que se vea que el constructor corrige.
      const first = await attempt(BUILT.replace("getElementById('n')", "getElementById('nada')"), 'Primera versión');
      const second = first ? await attempt(BUILT, 'Corrige el contador') : '';
      const text = `He hecho una View que **cuenta las conversaciones sin leer** y pone el número junto a su nombre.\n\n- Usa \`cuelebre.search\`.\n- Se actualiza sola.\n\n${first ? ' La primera versión fallaba al pintar y la he corregido.' : ''} No pide ningún permiso. (${ask.slice(0, 40)})${second ? ` Sigue fallando: ${second}` : ''}`;
      for (const part of text.match(/.{1,24}/g) ?? []) {
        await wait(30);
        emitAi({ token, text: part });
      }
      return { text, cut: false, spent: 42000 };
    },
    async viewBuildForget() {},
    async viewPreviewReport(id, report) {
      reports.get(id)?.(report);
      reports.delete(id);
    },
    async onViewPreview(handler) {
      previews.add(handler);
      return () => previews.delete(handler);
    },
  };
}
