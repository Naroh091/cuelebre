<script lang="ts">
  // La zona de Views: el inicio con las instaladas y las plantillas, una View a página completa, o el editor.
  import { app } from '../lib/app.svelte';
  import { api, type View } from '../lib/api';
  import { ORIGIN, grantable, grantText, views } from '../lib/views.svelte';
  import { TEMPLATES, type Template } from '../views/templates';
  import Icon from './Icon.svelte';
  import ViewEditor from './ViewEditor.svelte';
  import ViewFrame from './ViewFrame.svelte';

  const screen = $derived(views.screen);
  const page = $derived(screen?.kind === 'page' ? views.get(screen.id) : undefined);
  let picker = $state<HTMLInputElement>();
  /** La View con el menú de gestión abierto, y la que se está renombrando. */
  let menuFor = $state<number | null>(null);
  let renaming = $state<{ id: number; name: string } | null>(null);
  let removing = $state<number | null>(null);

  async function act(work: () => Promise<unknown>, done?: string) {
    menuFor = null;
    const why = await views.attempt(work);
    if (why) app.say(`No se ha podido: ${why}`, true);
    else if (done) app.say(done);
  }

  const use = (t: Template) =>
    act(async () => {
      const v = await views.create(t.manifest, t.source, t.key);
      if (v.manifest.placement === 'page') views.screen = { kind: 'page', id: v.id };
      else await views.pin(v, true);
    });

  async function onFile(e: Event) {
    const file = (e.currentTarget as HTMLInputElement).files?.[0];
    (e.currentTarget as HTMLInputElement).value = '';
    if (!file) return;
    if (file.size > 700_000) return app.say('Ese fichero es demasiado grande para ser una View.', true);
    const content = await file.text();
    await act(() => views.install(content), 'Instalada, sin ningún permiso. Decide en la hoja qué le dejas hacer.');
  }

  const exportView = (v: View) =>
    act(async () => {
      const name = await (await api()).viewExport(v.id);
      app.say(`Guardada en Descargas como ${name}.`);
    });

  async function rename() {
    const r = renaming;
    const v = r && views.get(r.id);
    renaming = null;
    if (v && r.name.trim() && r.name.trim() !== v.manifest.name) await act(() => views.rename(v, r.name.trim()));
  }

  function focused(node: HTMLInputElement) {
    node.focus();
    node.select();
  }

  const has = (v: View) =>
    grantable(v.manifest)
      .filter((g) => v.granted.includes(g) && g !== 'ai-remote')
      .map((g) => grantText(g, '').name.toLowerCase());
</script>

{#if screen?.kind === 'edit'}
  {#key `${screen.id}`}
    <ViewEditor id={screen.id} from={screen.from} />
  {/key}
{:else if screen?.kind === 'page' && page}
  <div class="full">
    <header>
      <button class="ib" onclick={() => (views.screen = { kind: 'home' })} aria-label="Volver a todas las Views" title="Todas las Views"><span class="back"><Icon name="chev" /></span></button>
      <h2>{page.manifest.name}</h2>
      <span class="grow"></span>
      {#if grantable(page.manifest).length}<button class="btn sm" onclick={() => (views.consent = page)}><Icon name="shield" size={13} /> Permisos</button>{/if}
      <button class="btn sm" onclick={() => (views.screen = { kind: 'edit', id: page.id })}><Icon name="draft" size={13} /> Editar</button>
    </header>
    {#await views.source(page) then source}
      {#key page.granted.join()}
        <ViewFrame id={page.id} {source} placement="page" title={page.manifest.name} onbadge={(b) => views.setBadge(page.id, b)} />
      {/key}
    {:catch}
      <p class="none">No se ha podido cargar esta View.</p>
    {/await}
  </div>
{:else}
  <div class="home scroll">
    <div class="top">
      <div>
        <h2>Views</h2>
        <p class="lead">Mini-aplicaciones sobre tu correo: un tablero, un resumen, lo que se te ocurra. Funcionan en este equipo, aisladas, y solo ven lo que tú les dejes.</p>
      </div>
      <div class="acts">
        <button class="btn pri" onclick={() => (views.screen = { kind: 'edit', id: null })}><Icon name="plus" size={15} /> Crear una View</button>
        <button class="btn" onclick={() => picker?.click()}>Instalar desde un fichero</button>
        <input bind:this={picker} type="file" accept=".json,application/json" hidden onchange={onFile} />
      </div>
    </div>

    <h3>Las tuyas</h3>
    {#if views.list.length}
      <ul class="mine">
        {#each views.list as v (v.id)}
          <li class:going={views.leaving.includes(v.id)} aria-busy={views.leaving.includes(v.id)}>
            <div class="what">
              {#if renaming?.id === v.id}
                <input type="text" bind:value={renaming.name} aria-label="Nombre de la View" use:focused onblur={() => (renaming = null)} onkeydown={(e) => (e.key === 'Enter' ? void rename() : e.key === 'Escape' && (renaming = null))} maxlength="60" />
              {:else}
                <b>{v.manifest.name}{#if v.badge}<span class="badge">{v.badge}</span>{/if}</b>
              {/if}
              <small>{v.manifest.description}</small>
              <small class="meta">
                {v.manifest.placement === 'page' ? 'Página' : 'Panel junto a la conversación'}. {ORIGIN(v.origin)}.
                {#if has(v).length}Puede {has(v).join(' y ')}.{:else if grantable(v.manifest).length}Sin permisos concedidos.{:else}No pide permisos.{/if}
              </small>
            </div>
            <div class="acts">
              {#if views.leaving.includes(v.id)}
                <span class="busy" role="status"><i class="spin" aria-hidden="true"></i>Borrando…</span>
              {:else if removing === v.id}
                <span class="sure">¿Borrarla, con sus datos?</span>
                <button class="btn sm" onclick={() => ((removing = null), act(() => views.remove(v), 'Borrada.'))}>Borrar</button>
                <button class="btn sm" onclick={() => (removing = null)}>No</button>
              {:else}
                {#if v.manifest.placement === 'page'}
                  <button class="btn sm pri" onclick={() => (views.screen = { kind: 'page', id: v.id })}>Abrir</button>
                {:else}
                  <button class="btn sm" aria-pressed={v.pinned} onclick={() => act(async () => (await views.pin(v, !v.pinned), !v.pinned && views.toggleDock(true)))}>{v.pinned ? 'Dejar de mostrar' : 'Mostrar junto a las conversaciones'}</button>
                {/if}
                <span class="menu">
                  <button class="ib" class:open={menuFor === v.id} aria-haspopup="menu" aria-expanded={menuFor === v.id} aria-label={`Más opciones de ${v.manifest.name}`} onclick={() => (menuFor = menuFor === v.id ? null : v.id)}><Icon name="dots" size={16} /></button>
                  {#if menuFor === v.id}
                    <div class="pop" role="menu">
                      <button role="menuitem" onclick={() => ((menuFor = null), (views.screen = { kind: 'edit', id: v.id }))}>Editar</button>
                      {#if grantable(v.manifest).length}<button role="menuitem" onclick={() => ((menuFor = null), (views.consent = v))}>Permisos</button>{/if}
                      {#if v.manifest.placement === 'page'}<button role="menuitem" onclick={() => act(() => views.pin(v, !v.pinned))}>{v.pinned ? 'Quitar de la barra lateral' : 'Fijar en la barra lateral'}</button>{/if}
                      <button role="menuitem" onclick={() => ((menuFor = null), (renaming = { id: v.id, name: v.manifest.name }))}>Cambiar el nombre</button>
                      <button role="menuitem" onclick={() => act(() => views.duplicate(v))}>Duplicar</button>
                      <button role="menuitem" onclick={() => exportView(v)}>Guardar como fichero</button>
                      <button role="menuitem" class="danger" onclick={() => ((menuFor = null), (removing = v.id))}>Borrar</button>
                    </div>
                  {/if}
                </span>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="none">Todavía no tienes ninguna. Empieza por una plantilla o crea la tuya.</p>
    {/if}

    <h3>Plantillas</h3>
    <p class="lead">Al usar una se hace una copia tuya, que puedes cambiar a tu gusto.</p>
    <ul class="tpl">
      {#each TEMPLATES as t (t.key)}
        <li>
          <div class="cover" class:narrow={t.manifest.placement === 'panel'} aria-hidden="true" inert>
            <div class="scale"><ViewFrame id={null} source={t.source} placement="page" mock thread={1} title={`Muestra de ${t.manifest.name}`} /></div>
          </div>
          <b>{t.manifest.name}</b>
          <small>{t.manifest.description}</small>
          <small class="meta">{t.manifest.placement === 'page' ? 'Página' : 'Panel'}. {t.manifest.permissions.length ? `Pide ${grantable(t.manifest).filter((g) => g !== 'ai-remote').map((g) => grantText(g, '').name.toLowerCase()).join(' y ')}.` : 'No pide permisos.'}</small>
          <div class="acts">
            <button class="btn sm" onclick={() => use(t)}>Usar</button>
            <button class="btn sm" onclick={() => (views.screen = { kind: 'edit', id: null, from: t })}>Partir de ella</button>
          </div>
        </li>
      {/each}
    </ul>
  </div>
{/if}

<style>
  .home {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 22px 28px 32px;
  }
  .full {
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
  h2 {
    font: 600 18px var(--ui);
  }
  header h2 {
    font-size: 14px;
  }
  h3 {
    font: 600 13px var(--ui);
    color: var(--ink2);
    margin: 26px 0 6px;
  }
  .top {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 24px;
    flex-wrap: wrap;
  }
  .lead {
    color: var(--ink2);
    max-width: 60ch;
    line-height: 1.5;
    margin: 4px 0 0;
  }
  .none {
    color: var(--mut);
    padding: 8px 0;
  }
  .acts {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }
  ul {
    list-style: none;
    padding: 0;
  }
  .mine li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
    padding: 12px 0;
    border-bottom: 1px solid var(--line2);
  }
  .what {
    min-width: 0;
  }
  b {
    display: block;
    font-weight: 600;
  }
  small {
    display: block;
    font-size: 12.5px;
    color: var(--ink2);
    max-width: 70ch;
  }
  .meta {
    color: var(--mut);
    margin-top: 2px;
  }
  .badge {
    margin-left: 8px;
    padding: 0 7px;
    border-radius: 99px;
    background: var(--acc);
    color: #fff;
    font-size: 11.5px;
    font-weight: 600;
  }
  .sure {
    font-size: 12.5px;
    color: var(--bad);
  }
  .menu {
    position: relative;
  }
  .pop {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    z-index: 5;
    min-width: 220px;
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
  .pop button:hover {
    background: var(--bg3);
  }
  .danger {
    color: var(--bad);
  }
  .what input {
    padding: 3px 8px;
    border: 1px solid var(--acc);
    border-radius: var(--r1);
    background: var(--bg2);
    color: var(--ink);
    font: inherit;
    font-weight: 600;
  }
  .tpl {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(250px, 1fr));
    gap: 18px;
    margin-top: 12px;
  }
  .tpl li {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .tpl .acts {
    margin-top: 8px;
  }
  /* La portada es la propia plantilla, pintada en pequeño con datos de ejemplo. */
  .cover {
    height: 170px;
    margin-bottom: 8px;
    overflow: hidden;
    border-radius: var(--r2);
    background: var(--bg2);
    box-shadow: inset 0 0 0 1px var(--line2);
    pointer-events: none;
  }
  .scale {
    display: flex;
    width: 250%;
    height: 425px;
    transform: scale(0.4);
    transform-origin: 0 0;
  }
  .narrow .scale {
    width: 320px;
    height: 340px;
    transform: scale(0.5);
    margin: 0 auto;
    transform-origin: 50% 0;
  }
  .going .what {
    opacity: 0.5;
  }
  .busy {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
    color: var(--mut);
  }
  .spin {
    width: 13px;
    height: 13px;
    border-radius: 50%;
    border: 1.5px solid color-mix(in srgb, currentColor 25%, transparent);
    border-top-color: currentColor;
    animation: turn 0.8s linear infinite;
  }
  @keyframes turn {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation-duration: 2.4s;
    }
  }
</style>
