<script lang="ts">
  // El editor de una View: a la izquierda se le pide al constructor (o se ajusta a mano); a la derecha se ve
  // funcionando con datos de ejemplo. El constructor nunca ve correo de verdad: solo cómo ha ido el pintado.
  import { untrack } from 'svelte';
  import { ai } from '../lib/ai.svelte';
  import { api, errorText, type ViewBuilt, type ViewGrant, type ViewManifest, type ViewPermission, type ViewRevision } from '../lib/api';
  import { app } from '../lib/app.svelte';
  import { grantText, views } from '../lib/views.svelte';
  import type { Template } from '../views/templates';
  import Icon from './Icon.svelte';
  import Markdown from './Markdown.svelte';
  import ViewFrame from './ViewFrame.svelte';

  let { id, from }: { id: number | null; from?: Template } = $props();

  const BLANK = `<h1>Mi View</h1>\n<p class="muted" id="estado">Cargando…</p>\n<script>\n  cuelebre.accounts().then((cuentas) => {\n    document.getElementById('estado').textContent = 'Cuentas: ' + cuentas.map((c) => c.email).join(', ');\n  });\n<\/script>\n`;
  type Version = { manifest: ViewManifest; source: string };
  /** `old`: de una sesión anterior, guardado con la View. */
  type Turn = { q: string; a: string; step: string | null; busy: boolean; error: string | null; old?: boolean };

  const existing = untrack(() => (id === null ? undefined : views.get(id)));
  let manifest = $state<ViewManifest>(structuredClone(untrack(() => $state.snapshot(existing?.manifest) ?? from?.manifest)) ?? { name: '', description: '', placement: 'page', permissions: [], hosts: [], api: 1 });
  let source = $state(untrack(() => from?.source) ?? (existing ? '' : BLANK));
  let loaded = $state(!existing);
  let saved = $state<Version | null>(null);
  /** Lo anterior a cada cambio del constructor, para deshacerlo. */
  let history = $state<Version[]>([]);
  let tab = $state<'preview' | 'code'>('preview');
  let seq = $state(0);
  let shown = $state(untrack(() => source));
  let problem = $state('');
  let turns = $state<Turn[]>([]);
  let ask = $state('');
  let spent = $state<number | null>(0);
  let limit = $state(1_000_000);
  let revisions = $state<ViewRevision[] | null>(null);
  let saving = $state(false);
  let log = $state<HTMLDivElement>();
  /** La muestra con el correo de verdad en vez de con datos de ejemplo. Solo en una View ya guardada. */
  let real = $state(false);
  /** Lo pedido en esta sesión: el constructor solo recuerda esto. */
  let asked = 0;
  /** La previsualización de la que el constructor espera noticias. */
  let awaiting: number | null = null;
  let stop: (() => void) | null = null;
  const chat = Math.floor(Math.random() * 2 ** 31);
  const busy = $derived(turns.some((t) => t.busy));
  const dirty = $derived(!saved || saved.source !== source || JSON.stringify(saved.manifest) !== JSON.stringify(manifest));
  const mockGrants = $derived<ViewGrant[]>([...manifest.permissions.filter((p): p is 'bodies' | 'modify' | 'ai' => p !== 'network'), 'ai-remote']);
  const dollars = (micros: number) => (micros / 1_000_000).toLocaleString('es-ES', { style: 'currency', currency: 'USD' });
  const PERMISSIONS: ViewPermission[] = ['bodies', 'modify', 'ai'];
  const IDEAS = ['Un resumen de lo que ha llegado hoy, agrupado por remitente', 'Una lista de los correos con factura de este mes', 'Un panel con las últimas conversaciones de quien me escribe'];

  $effect(() => {
    let off = () => {};
    let gone = false;
    void (async () => {
      const b = await api();
      if (existing) {
        try {
          source = shown = await b.viewSource(existing.id, null);
          saved = { manifest: $state.snapshot(manifest), source };
        } catch (e) {
          problem = errorText(e);
        }
        loaded = true;
        // Lo hablado al hacerla, para tenerlo delante. Si no se puede leer, se sigue sin ello.
        const past = await b.viewChat(existing.id).catch(() => []);
        if (!gone && !turns.length) turns = past.map((t) => ({ ...t, step: null, busy: false, error: null, old: true }));
      }
      const stopListening = await b.onViewPreview((p) => {
        // Solo lo que pide el constructor de esta sesión.
        if (!turns.some((t) => t.busy)) return;
        history.push({ manifest: $state.snapshot(manifest), source });
        manifest = { ...p.manifest, hosts: [], api: 1 };
        source = p.source;
        awaiting = p.id;
        // El constructor prueba siempre con datos de ejemplo: de tu correo no le llega nada.
        real = false;
        show();
        tab = 'preview';
      });
      if (gone) stopListening();
      else off = stopListening;
    })();
    return () => {
      gone = true;
      off();
      stop?.();
      void api().then((b) => b.viewBuildForget(chat));
    };
  });

  // Al escribir el código a mano, la muestra se repinta cuando se deja de teclear.
  $effect(() => {
    if (source === shown || awaiting !== null) return;
    const t = setTimeout(show, 700);
    return () => clearTimeout(t);
  });
  $effect(() => {
    void turns.at(-1)?.a;
    void turns.at(-1)?.step;
    log?.scrollTo({ top: log.scrollHeight });
  });

  function show() {
    shown = source;
    problem = '';
    seq += 1;
  }

  function onReport(error: string) {
    problem = error;
    if (awaiting === null) return;
    const waiting = awaiting;
    awaiting = null;
    void api().then((b) => b.viewPreviewReport(waiting, error));
  }

  function send(text: string) {
    const q = text.trim();
    if (!q || busy) return;
    ask = '';
    turns.push({ q, a: '', step: null, busy: true, error: null });
    const turn = turns[turns.length - 1]!;
    const first = asked === 0;
    asked += 1;
    const r = ai.run<ViewBuilt>(
      (b, token) => b.viewBuild(chat, q, first && source.trim() && source !== BLANK ? source : null, limit, token),
      (e) => {
        if (e.text) turn.a += e.text;
        else if (e.tool) turn.step = e.done === false ? (e.label ?? 'Trabajando') : null;
      },
    );
    stop = r.stop;
    r.done
      .then((built) => {
        turn.a = built.text;
        spent = built.spent;
        if (built.cut) turn.error = 'Se ha quedado a medias. Pídele que siga.';
      })
      .catch((e) => (turn.error = errorText(e)))
      .finally(() => {
        turn.busy = false;
        turn.step = null;
        stop = null;
        awaiting = null;
      });
  }

  function undo() {
    const last = history.pop();
    if (!last) return;
    manifest = last.manifest;
    source = last.source;
    show();
  }

  function toggle(p: ViewPermission) {
    manifest.permissions = manifest.permissions.includes(p) ? manifest.permissions.filter((x) => x !== p) : [...manifest.permissions, p];
  }

  async function save() {
    if (!manifest.name.trim()) return app.say('Ponle un nombre a la View antes de guardarla.', true);
    saving = true;
    const m = $state.snapshot(manifest);
    try {
      if (id === null) {
        const v = await views.create(m, source, from?.key ?? null);
        await keepChat(v.id);
        if (v.manifest.placement === 'panel') await views.pin(v, true);
        views.screen = v.manifest.placement === 'page' ? { kind: 'page', id: v.id } : { kind: 'home' };
        app.say(v.manifest.placement === 'panel' ? 'Guardada. La verás junto a las conversaciones.' : 'Guardada.');
      } else {
        await views.update(id, m, source, turns.at(-1)?.q.slice(0, 80) ?? 'Cambio a mano');
        await keepChat(id);
        saved = { manifest: m, source };
        revisions = null;
        app.say('Guardada.');
      }
    } catch (e) {
      app.say(`No se ha podido guardar: ${errorText(e)}`, true);
    }
    saving = false;
  }

  /** Guarda con la View lo pedido y lo respondido, para verlo al volver a editarla. */
  async function keepChat(view: number) {
    const chat = turns.filter((t) => !t.busy && t.a).map((t) => ({ q: t.q.slice(0, 4000), a: t.a.slice(0, 8000) }));
    if (!chat.length) return;
    // Que no se guarde la conversación no impide guardar la View.
    await (await api()).viewChatSave(view, chat.slice(-40)).catch(() => {});
  }

  async function toggleRevisions() {
    if (revisions || id === null) return void (revisions = null);
    try {
      revisions = await (await api()).viewRevisions(id);
    } catch (e) {
      app.say(errorText(e), true);
    }
  }

  async function restore(r: ViewRevision) {
    if (id === null) return;
    revisions = null;
    try {
      const b = await api();
      const v = await b.viewRestore(id, r.id);
      await views.load();
      manifest = structuredClone(v.manifest);
      source = await b.viewSource(id, null);
      saved = { manifest: structuredClone(v.manifest), source };
      show();
      app.say('Has vuelto a esa versión.');
    } catch (e) {
      app.say(`No se ha podido volver: ${errorText(e)}`, true);
    }
  }

  function leave() {
    views.screen = id !== null && views.get(id)?.manifest.placement === 'page' ? { kind: 'page', id } : { kind: 'home' };
  }
  const when = (at: number) => new Date(at * 1000).toLocaleString('es-ES', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
</script>

<div class="ed">
  <header>
    <button class="ib" onclick={leave} aria-label="Salir del editor" title="Salir del editor"><span class="back"><Icon name="chev" /></span></button>
    <input class="name" type="text" bind:value={manifest.name} placeholder="Nombre de la View" aria-label="Nombre de la View" maxlength="60" />
    <span class="grow"></span>
    {#if history.length}<button class="btn sm" onclick={undo} disabled={busy}>Deshacer el último cambio</button>{/if}
    {#if id !== null}
      <span class="menu">
        <button class="btn sm" aria-haspopup="menu" aria-expanded={!!revisions} onclick={toggleRevisions}><Icon name="clock" size={13} /> Versiones</button>
        {#if revisions}
          <div class="pop" role="menu">
            {#each revisions as r, i (r.id)}
              <button role="menuitem" disabled={i === 0} onclick={() => restore(r)}><b>{r.note || 'Sin nota'}</b><small>{when(r.at)}{i === 0 ? '. La de ahora' : ''}</small></button>
            {/each}
          </div>
        {/if}
      </span>
    {/if}
    <button class="btn sm pri" onclick={save} disabled={saving || busy || !loaded || (!dirty && id !== null)}>{id === null ? 'Guardar la View' : 'Guardar los cambios'}</button>
  </header>

  <div class="cols">
    <section class="side" aria-label="Constructor">
      <div class="log scroll" bind:this={log}>
        {#if !turns.length}
          <div class="intro">
            {#if ai.ready}
              <p>Cuenta qué quieres ver y el constructor la escribe y la prueba con datos de ejemplo. No ve tu correo.</p>
              {#each IDEAS as idea (idea)}<button class="idea" onclick={() => send(idea)}>{idea}</button>{/each}
            {:else}
              <p><b>El constructor necesita un modelo de IA.</b> Añade un servicio en Preferencias › IA, o escribe la View a mano en la pestaña «Código».</p>
            {/if}
          </div>
        {/if}
        {#each turns as t, i (i)}
          {#if t.old && i === 0}<p class="past">Lo que hablaste al hacerla. El constructor no lo recuerda: parte de la View como está ahora.</p>{/if}
          <p class="q">{t.q}</p>
          <div class="a">
            {#if t.a}<Markdown text={t.a} />{/if}
            {#if t.step}<p class="step"><Icon name="sync" size={13} spin /> {t.step}…</p>{:else if t.busy && !t.a}<p class="step"><Icon name="sync" size={13} spin /> Pensando…</p>{/if}
            {#if t.error}<p class="err" role="alert">{t.error}</p>{/if}
          </div>
        {/each}
      </div>
      <form class="askbox" onsubmit={(e) => (e.preventDefault(), send(ask))}>
        <textarea bind:value={ask} rows="2" placeholder={turns.length ? 'Pide un cambio…' : 'Quiero una View que…'} aria-label="Qué quieres que haga la View" disabled={!ai.ready} onkeydown={(e) => e.key === 'Enter' && !e.shiftKey && (e.preventDefault(), send(ask))}></textarea>
        {#if busy}
          <button type="button" class="btn sm" onclick={() => stop?.()}><Icon name="stop" size={13} /> Parar</button>
        {:else}
          <button class="btn sm pri" disabled={!ask.trim() || !ai.ready}>Pedir</button>
        {/if}
      </form>
      <p class="spend">
        {#if spent === null}El servicio no tiene precios puestos: no se puede calcular el gasto.{:else}Gastado en esta sesión: {dollars(spent)} de{/if}
        <select bind:value={limit} aria-label="Tope de gasto de esta sesión">
          <option value={500_000}>{dollars(500_000)}</option>
          <option value={1_000_000}>{dollars(1_000_000)}</option>
          <option value={3_000_000}>{dollars(3_000_000)}</option>
          <option value={10_000_000}>{dollars(10_000_000)}</option>
        </select>
      </p>

      <details class="set">
        <summary>Ajustes de la View</summary>
        <label>Qué hace <input type="text" bind:value={manifest.description} maxlength="200" /></label>
        <label
          >Dónde se ve
          <select bind:value={manifest.placement}>
            <option value="page">A página completa</option>
            <option value="panel">En un panel junto a la conversación abierta</option>
          </select>
        </label>
        <fieldset>
          <legend>Permisos que pide</legend>
          {#each PERMISSIONS as p (p)}
            <label class="chk"><input type="checkbox" checked={manifest.permissions.includes(p)} onchange={() => toggle(p)} /> {grantText(p, '').name}</label>
          {/each}
          <small>Pedirlos no los concede: al guardar se te pregunta cuáles le das.</small>
        </fieldset>
      </details>
    </section>

    <section class="main" aria-label="La View">
      <div class="tabs" role="tablist">
        <button role="tab" aria-selected={tab === 'preview'} onclick={() => (tab = 'preview')}>Muestra</button>
        <button role="tab" aria-selected={tab === 'code'} onclick={() => (tab = 'code')}>Código</button>
        {#if problem && tab === 'code'}<span class="err">Falla: {problem}</span>{/if}
        {#if tab === 'preview'}
          <label class="with" title={id === null ? 'Guarda la View para probarla con tu correo.' : 'Con tu correo usa los permisos que ya le has dado, y lo que guarde se queda guardado.'}>
            Con
            <select value={real ? 'real' : 'mock'} onchange={(e) => ((real = e.currentTarget.value === 'real'), show())} disabled={busy} aria-label="Con qué datos se prueba">
              <option value="mock">datos de ejemplo</option>
              <option value="real" disabled={id === null}>tu correo{id === null ? ' (guárdala antes)' : ''}</option>
            </select>
          </label>
        {/if}
      </div>
      {#if !loaded}
        <p class="step pad"><Icon name="sync" size={13} spin /> Cargando…</p>
      {:else if tab === 'preview'}
        <div class="stage" class:narrow={manifest.placement === 'panel'}>
          {#key seq}
            <ViewFrame id={real ? id : null} source={shown} placement={manifest.placement} mock={!real} {mockGrants} thread={real ? (app.openThread?.id ?? null) : 1} title={`Muestra de ${manifest.name || 'la View'}`} onreport={onReport} />
          {/key}
        </div>
      {:else}
        <textarea class="code" bind:value={source} spellcheck="false" autocapitalize="off" autocomplete="off" aria-label="Código de la View"></textarea>
      {/if}
    </section>
  </div>
</div>

<style>
  .ed {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 14px 8px 8px;
    border-bottom: 1px solid var(--line2);
  }
  .back {
    display: inline-flex;
    transform: rotate(90deg);
  }
  .grow {
    flex: 1;
  }
  .name {
    width: min(34ch, 40%);
    padding: 4px 8px;
    border: 1px solid transparent;
    border-radius: var(--r1);
    background: none;
    color: var(--ink);
    font: 600 14px var(--ui);
  }
  .name:hover,
  .name:focus {
    border-color: var(--line);
    background: var(--bg2);
  }
  .cols {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .side {
    width: 340px;
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-right: 1px solid var(--line2);
  }
  .log {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 14px;
  }
  .past {
    font-size: 12px;
    color: var(--mut);
    line-height: 1.4;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--line2);
  }
  .with {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    color: var(--ink2);
  }
  .intro p,
  .a p {
    line-height: 1.5;
    color: var(--ink2);
    white-space: pre-wrap;
    margin-bottom: 8px;
  }
  .idea {
    display: block;
    width: 100%;
    margin-top: 6px;
    padding: 8px 10px;
    border-radius: var(--r1);
    background: var(--bg2);
    box-shadow: inset 0 0 0 1px var(--line2);
    text-align: left;
    line-height: 1.35;
  }
  .idea:hover {
    background: var(--bg3);
  }
  .q {
    margin: 10px 0 8px 28px;
    padding: 7px 10px;
    border-radius: var(--r2);
    background: var(--bg3);
    line-height: 1.4;
  }
  .step {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--mut);
    font-size: 12.5px;
  }
  .pad {
    padding: 16px;
  }
  .err {
    color: var(--bad);
    font-size: 12.5px;
  }
  .askbox {
    display: flex;
    align-items: flex-end;
    gap: 6px;
    padding: 8px 12px 4px;
    border-top: 1px solid var(--line2);
  }
  textarea,
  .set input[type='text'],
  select {
    border: 1px solid var(--line);
    border-radius: var(--r1);
    background: var(--bg2);
    color: var(--ink);
    font: inherit;
  }
  .askbox textarea {
    flex: 1;
    resize: none;
    padding: 6px 8px;
    line-height: 1.4;
  }
  .spend {
    padding: 2px 12px 8px;
    color: var(--mut);
    font-size: 12px;
  }
  .spend select {
    font-size: 12px;
    padding: 0 2px;
  }
  .set {
    border-top: 1px solid var(--line2);
    padding: 8px 12px 12px;
    font-size: 12.5px;
  }
  summary {
    cursor: pointer;
    font-weight: 600;
    color: var(--ink2);
  }
  .set label {
    display: grid;
    gap: 3px;
    margin-top: 8px;
    color: var(--ink2);
  }
  .set input[type='text'],
  .set select {
    padding: 4px 6px;
  }
  fieldset {
    border: 0;
    margin-top: 10px;
  }
  legend {
    color: var(--ink2);
  }
  .set .chk {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-top: 4px;
    color: var(--ink);
  }
  small {
    display: block;
    color: var(--mut);
    margin-top: 4px;
  }
  .main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .tabs {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--line2);
  }
  .tabs button {
    padding: 4px 10px;
    border-radius: var(--r1);
    color: var(--ink2);
  }
  .tabs button[aria-selected='true'] {
    background: var(--bg3);
    color: var(--ink);
    font-weight: 600;
  }
  .tabs .err {
    margin-left: 8px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .stage {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: auto;
  }
  .stage.narrow {
    width: 320px;
    margin: 12px auto;
    flex: none;
    border-radius: var(--r2);
    background: var(--bg2);
    box-shadow: inset 0 0 0 1px var(--line2);
  }
  .code {
    flex: 1;
    min-height: 0;
    resize: none;
    border: 0;
    border-radius: 0;
    padding: 12px 14px;
    background: var(--bg2);
    font:
      12.5px/1.5 ui-monospace,
      'SF Mono',
      Menlo,
      monospace;
    tab-size: 2;
    white-space: pre;
  }
  .menu {
    position: relative;
  }
  .pop {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    z-index: 5;
    width: 280px;
    max-height: 320px;
    overflow: auto;
    padding: 5px;
    border-radius: var(--r2);
    background: var(--bg2);
    box-shadow:
      0 0 0 1px var(--line),
      0 10px 28px rgb(0 0 0 / 0.18);
  }
  .pop button {
    display: block;
    width: 100%;
    padding: 6px 10px;
    border-radius: var(--r1);
    text-align: left;
  }
  .pop button:hover:not(:disabled) {
    background: var(--bg3);
  }
  .pop b {
    display: block;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
