<script lang="ts">
  // El marco de una View: un iframe sin origen ni permisos, y el único puente con él.
  //
  // Lo de dentro no es de fiar. No puede tocar esta página, ni la red, ni las órdenes de la aplicación;
  // solo mandar mensajes, que aquí se atienden uno a uno. De esos mensajes no se cree nada: qué View es
  // lo sabe este componente, no lo dice ella.
  import { untrack } from 'svelte';
  import { api, errorText, type ViewGrant, type ViewPlacement } from '../lib/api';
  import { app } from '../lib/app.svelte';
  import { compose } from '../lib/compose.svelte';
  import { look } from '../lib/look.svelte';
  import { buildDoc, themeTokens } from '../views/doc';
  import { mockCall, needs, type MockStore } from '../views/mockdata';

  type Props = {
    /** La View instalada; nulo en una previsualización, que no tiene. */
    id: number | null;
    source: string;
    placement: ViewPlacement;
    /** Con datos de ejemplo en vez de correo. */
    mock?: boolean;
    /** En una previsualización, los permisos que se dan por concedidos. */
    mockGrants?: ViewGrant[];
    /** La conversación abierta, para las de panel. */
    thread?: number | null;
    title: string;
    /** Vacío si se ha pintado bien; si no, el error resumido. */
    onreport?: (error: string) => void;
    onbadge?: (badge: string | null) => void;
  };
  let { id, source, placement, mock = false, mockGrants = ['bodies', 'modify', 'ai', 'ai-remote'], thread = null, title, onreport, onbadge }: Props = $props();

  let frame = $state<HTMLIFrameElement>();
  let status = $state<'loading' | 'ok' | 'error' | 'hung'>('loading');
  let problem = $state('');
  let height = $state(240);
  const doc = $derived(buildDoc(source));
  const store: MockStore = new Map();
  let reported = false;
  let lastPong = 0;

  const send = (message: Record<string, unknown>) => frame?.contentWindow?.postMessage({ cuelebre: 1, ...message }, '*');
  const context = () => ({ placement, theme: look.theme, thread, mock });

  function report(error: string) {
    if (error) {
      status = 'error';
      problem = error;
    } else if (status === 'loading') status = 'ok';
    if (!reported || error) onreport?.(error);
    reported = true;
  }

  /** Lo que la View pide hacer en la interfaz. No toca correo: solo lleva al usuario a un sitio. */
  async function navigate(method: string, params: Record<string, unknown>): Promise<unknown> {
    if (mock) return null;
    if (method === 'open.thread') await app.revealThread(Number(params.thread));
    else if (method === 'open.search') await app.go({ kind: 'search', query: String(params.query ?? '').slice(0, 300) });
    else if (method === 'open.compose') {
      const list = (v: unknown) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string').slice(0, 20).map((email) => ({ name: null, email })) : []);
      compose.startWith({ kind: 'compose', to: list(params.to), cc: list(params.cc), bcc: [], subject: String(params.subject ?? '').slice(0, 300), text: String(params.text ?? '').slice(0, 20000) });
    } else throw { code: 'invalid', message: `la API no tiene \`${method}\`` };
    return null;
  }

  async function answer(callId: unknown, method: string, params: Record<string, unknown>) {
    try {
      let value: unknown;
      if (method.startsWith('open.')) value = await navigate(method, params);
      else if (mock || id === null) {
        const permission = needs(method);
        if (permission && !mockGrants.includes(permission)) throw { code: 'denied', message: `la View no tiene el permiso «${permission}»` };
        value = mockCall(method, params, store);
      } else value = await (await api()).viewCall(id, method, params);
      if (method === 'badge') onbadge?.((value as { badge: string | null }).badge);
      send({ type: 'result', id: callId, ok: true, value });
    } catch (e) {
      const code = typeof e === 'object' && e && 'code' in e ? String(e.code) : 'error';
      send({ type: 'result', id: callId, ok: false, error: { code, message: errorText(e) } });
    }
  }

  function onMessage(event: MessageEvent) {
    // Solo se escucha a este marco, venga lo que venga de otros.
    if (!frame || event.source !== frame.contentWindow) return;
    const m = event.data as Record<string, unknown> | null;
    if (!m || typeof m !== 'object' || m.cuelebre !== 1) return;
    if (m.type === 'hello') send({ type: 'init', code: doc.code, tokens: themeTokens(), context: context() });
    else if (m.type === 'call' && typeof m.method === 'string') void answer(m.id, m.method, m.params && typeof m.params === 'object' ? (m.params as Record<string, unknown>) : {});
    else if (m.type === 'ready') {
      if (typeof m.height === 'number') height = m.height;
      // Un momento más, por si falla lo que arranca al cargar.
      setTimeout(() => report(''), 600);
    } else if (m.type === 'error') report(String(m.message ?? 'error').slice(0, 300));
    else if (m.type === 'size' && typeof m.height === 'number') height = Math.min(Math.max(m.height, 80), 4000);
    else if (m.type === 'pong') lastPong = Date.now();
  }

  $effect(() => {
    // Cada versión empieza de cero.
    void doc;
    untrack(() => {
      status = 'loading';
      problem = '';
      reported = false;
      lastPong = Date.now();
    });
    window.addEventListener('message', onMessage);
    // Si deja de contestar, es que su código no suelta el hilo.
    const beat = setInterval(() => {
      if (document.hidden) return void (lastPong = Date.now());
      send({ type: 'ping', n: Date.now() });
      if (Date.now() - lastPong > 6000 && status !== 'hung') {
        status = 'hung';
        if (!reported) onreport?.('No ha terminado de cargar: su código no acaba.');
        reported = true;
      }
    }, 2000);
    return () => {
      window.removeEventListener('message', onMessage);
      clearInterval(beat);
    };
  });

  // El tema y la conversación abierta cambian sin recargar la View.
  $effect(() => {
    const theme = look.theme;
    void look.look;
    const t = setTimeout(() => send({ type: 'theme', theme, tokens: themeTokens() }), 60);
    return () => clearTimeout(t);
  });
  $effect(() => {
    const now = thread;
    untrack(() => send({ type: 'event', name: 'thread', detail: now }));
  });
  $effect(() => {
    void app.changes;
    untrack(() => send({ type: 'event', name: 'changed', detail: null }));
  });
</script>

<div class="wrap" class:panel={placement === 'panel'}>
  {#key doc.srcdoc}
    <iframe bind:this={frame} {title} sandbox="allow-scripts" referrerpolicy="no-referrer" srcdoc={doc.srcdoc} style:height={placement === 'panel' ? `${height}px` : undefined}></iframe>
  {/key}
  {#if status === 'error'}
    <p class="diag" role="alert"><b>La View ha fallado.</b> {problem}</p>
  {:else if status === 'hung'}
    <p class="diag" role="alert"><b>La View no responde.</b> Su código no termina. Ciérrala o corrígela.</p>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  iframe {
    flex: 1;
    width: 100%;
    min-height: 0;
    border: 0;
    background: transparent;
    color-scheme: normal;
  }
  .panel iframe {
    flex: none;
  }
  .diag {
    margin: 0 12px 12px;
    padding: 8px 12px;
    border-radius: var(--r1);
    background: var(--bad-bg);
    color: var(--bad);
    font-size: 12.5px;
  }
  .diag b {
    font-weight: 600;
  }
</style>
