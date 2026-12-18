<script lang="ts">
  // Armazón de la app: cabecera con escena, carril, espacio de trabajo (lista y lectura), panel derecho y barra de estado.
  import { agents } from './lib/agents.svelte';
  import { ai } from './lib/ai.svelte';
  import Approvals from './components/Approvals.svelte';
  import { app } from './lib/app.svelte';
  import { compose } from './lib/compose.svelte';
  import { look } from './lib/look.svelte';
  import { UNDO_KEY, commandFor, fromMenu, isUndo, runCommand } from './lib/shortcuts';
  import { settings } from './lib/settings.svelte';
  import { ui } from './lib/ui.svelte';
  import { views } from './lib/views.svelte';
  import ViewConsent from './components/ViewConsent.svelte';
  import ViewDock from './components/ViewDock.svelte';
  import Views from './components/Views.svelte';
  import AppearancePanel from './components/AppearancePanel.svelte';
  import Ask from './components/Ask.svelte';
  import CommandPalette from './components/CommandPalette.svelte';
  import AddAccount from './components/AddAccount.svelte';
  import ConfirmDialog from './components/ConfirmDialog.svelte';
  import Header from './components/Header.svelte';
  import Icon from './components/Icon.svelte';
  import Menu from './components/Menu.svelte';
  import PersonPanel from './components/PersonPanel.svelte';
  import Preferences from './components/Preferences.svelte';
  import Rail from './components/Rail.svelte';
  import Reader from './components/Reader.svelte';
  import Scene from './components/Scene.svelte';
  import StatusBar from './components/StatusBar.svelte';
  import SyncIntro from './components/SyncIntro.svelte';
  import ThreadList from './components/ThreadList.svelte';
  import Welcome from './components/Welcome.svelte';

  const LW_KEY = 'cuelebre.lista.ancho';
  const LW_MIN = 280;
  const LW_MAX = 560;

  function storedWidth(): number {
    try {
      const n = Number(localStorage.getItem(LW_KEY));
      return n >= LW_MIN && n <= LW_MAX ? n : 352;
    } catch {
      return 352;
    }
  }
  let listWidth = $state(storedWidth());
  let dragging = $state(false);
  let split = $state<HTMLDivElement>();

  $effect(() => {
    const stopLook = look.start();
    let stopApp = () => {};
    let gone = false;
    const stopSends = compose.listen();
    let stopAi = () => {};
    void ai.start().then((stop) => (gone ? stop() : (stopAi = stop)));
    let stopAgents = () => {};
    void agents.start().then((stop) => (gone ? stop() : (stopAgents = stop)));
    void app.start().then((stop) => (gone ? stop() : (stopApp = stop)));
    void views.start();
    return () => {
      gone = true;
      stopLook();
      stopSends();
      stopAi();
      stopAgents();
      stopApp();
    };
  });

  // Lo que la IA ha dicho de las conversaciones a la vista.
  $effect(() => {
    const ids = app.threads.map((t) => t.id);
    ai.onSorted = () => void ai.learn(app.threads.map((t) => t.id));
    if (ai.config?.triage) void ai.learn(ids);
  });

  // Lo pedido desde fuera (un enlace de correo, un aviso) espera a que haya cuentas cargadas.
  $effect(() => {
    if (app.ready && app.accounts.length) void compose.attend();
  });
  $effect(() => {
    if (app.ready) app.showUnread(app.inboxUnread);
  });

  function setWidth(px: number) {
    listWidth = Math.round(Math.min(LW_MAX, Math.max(LW_MIN, px)));
    try {
      localStorage.setItem(LW_KEY, String(listWidth));
    } catch {
      // Sin almacenamiento, el ancho dura lo que la sesión.
    }
  }
  function onResizeDown(e: PointerEvent) {
    dragging = true;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function onResizeMove(e: PointerEvent) {
    if (dragging && split) setWidth(e.clientX - split.getBoundingClientRect().left);
  }
  function onResizeKey(e: KeyboardEvent) {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    e.preventDefault();
    e.stopPropagation();
    setWidth(listWidth + (e.key === 'ArrowLeft' ? -16 : 16));
  }

  function refuseFiles(e: DragEvent) {
    if (!e.dataTransfer?.types.includes('Files') || e.defaultPrevented) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = 'none';
  }

  function onKey(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      if (app.introId || ui.prefs || ui.addAccount) return;
      app.paletteOpen = !app.paletteOpen;
      return;
    }
    const command = commandFor(e);
    if (command) {
      if (fromMenu) return;
      e.preventDefault();
      if (!e.repeat) runCommand(command);
      return;
    }
    if (isUndo(e)) {
      // Escribiendo, ⌘Z deshace texto.
      if (app.paletteOpen || ui.confirm || ui.prefs || (e.target as HTMLElement).closest('input, textarea, [contenteditable]')) return;
      if (!e.repeat && app.undo()) e.preventDefault();
      return;
    }
    // Con una View delante, las teclas de la lista no deben tocar un correo que no se ve.
    if (views.screen || views.consent) return;
    if (app.paletteOpen || ui.confirm || ui.prefs || ui.addAccount || app.introId || app.quick || e.metaKey || e.ctrlKey || e.altKey) return;
    const el = e.target as HTMLElement;
    if (el.closest('input, textarea, select, [contenteditable], [role="menu"]')) return;

    if (e.key === 'Escape') {
      if (ui.closeMenu()) return;
      if (look.panelOpen) {
        look.panelOpen = false;
        document.getElementById('lookbtn')?.focus();
      } else if (app.openKey) app.closeThread();
      return;
    }
    if (!app.accounts.length) return;
    if (e.key === '/') {
      e.preventDefault();
      document.getElementById('q')?.focus();
      return;
    }
    // Las flechas y el Intro solo mueven la lista si el foco no está en otro control.
    const free = el === document.body || !!el.closest('[role="listbox"]');
    const onControl = !!el.closest('button, a');
    const t = app.activeThread;
    switch (e.key) {
      case 'j':
        app.moveCursor(1);
        break;
      case 'k':
        app.moveCursor(-1);
        break;
      case 'ArrowDown':
      case 'ArrowUp':
        if (!free) return;
        app.moveCursor(e.key === 'ArrowDown' ? 1 : -1);
        break;
      case 'Enter':
        if (onControl || !app.cursorThread) return;
        // Intro sobre un borrador ya abierto sigue escribiéndolo.
        if (app.openKey === app.cursorKey && app.messages.length && app.messages.every((m) => m.flags.draft)) {
          void compose.edit(app.messages[app.messages.length - 1]!);
          break;
        }
        void app.open(app.cursorThread);
        break;
      case 'f':
        compose.respondLast('forward');
        break;
      case 'e':
        if (t) void app.archive(t);
        break;
      case 'Delete':
      case 'Backspace':
        // Sin repetición: dejar la tecla pulsada no debe llevarse varias conversaciones.
        if (!e.repeat) runCommand('trash');
        break;
      case '#':
        if (t) void app.trash(t);
        break;
      case 's':
        if (t) void app.toggleFlag(t);
        break;
      case 'u':
        if (t) void app.toggleSeen(t);
        break;
      case 'v':
        if (app.openThread) document.getElementById('movebtn')?.click();
        break;
      default:
        return;
    }
    e.preventDefault();
  }
</script>

<!-- Un fichero soltado fuera del redactor no debe hacer nada: sin esto, la ventana intentaría abrirlo. -->
<svelte:window onkeydown={onKey} onblur={() => compose.flush()} ondragover={refuseFiles} ondrop={refuseFiles} />

<div class="app">
  <Scene />
  <Header />

  {#if !app.ready}
    <div class="boot" role="status"><Icon name="sync" spin /> Abriendo tu correo…</div>
  {:else if app.fatal}
    <div class="boot" role="alert">
      <p><b>Cuelebre no ha podido arrancar.</b></p>
      <p>{app.fatal}</p>
    </div>
  {:else if !app.accounts.length}
    <Welcome />
  {:else}
    <div class="main">
      <Rail />
      <section class="work">
        <div class="tabs" data-tauri-drag-region="deep">
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div class="tab veiled" class:on={!views.screen} onclick={() => (views.screen = null)}>
            <Icon name="inbox" />
            <h1 title={app.title}>{app.title}</h1>
            {#if !app.loading && !app.listError}
              {@const n = app.threads.length + app.shownDrafts.length}
              <span class="tcount" title={`${n} ${n === 1 ? 'conversación cargada' : 'conversaciones cargadas'}`}>{n}{app.hasMore ? '+' : ''}</span>
            {/if}
            {#if app.view.kind === 'search'}
              {@const q = app.view.query}
              {@const kept = settings.values.savedSearches.includes(q)}
              <button
                class="ib"
                aria-pressed={kept}
                onclick={() => settings.set('savedSearches', kept ? settings.values.savedSearches.filter((x) => x !== q) : [...settings.values.savedSearches, q].slice(-12))}
                aria-label={kept ? 'Quitar de las búsquedas guardadas' : 'Guardar esta búsqueda en la barra lateral'}
                title={kept ? 'Quitar de las búsquedas guardadas' : 'Guardar esta búsqueda'}><Icon name="star" size={14} filled={kept} /></button
              >
              <button class="ib" onclick={() => app.go({ kind: 'folder', accountId: null, folderId: null })} aria-label="Cerrar la búsqueda y volver a la bandeja" title="Cerrar la búsqueda"><Icon name="x" size={14} /></button>
            {/if}
          </div>
          {#if views.screen}
            {@const open = 'id' in views.screen && views.screen.id !== null ? views.get(views.screen.id) : undefined}
            <div class="tab on veiled">
              <Icon name="grid" />
              <h1>{views.screen.kind === 'edit' ? (open ? `Editar ${open.manifest.name}` : 'Nueva View') : (open?.manifest.name ?? 'Views')}</h1>
              <button class="ib" onclick={() => (views.screen = null)} aria-label="Cerrar y volver al correo" title="Volver al correo"><Icon name="x" size={14} /></button>
            </div>
          {:else}
            <button class="tabnew" onclick={() => (views.screen = { kind: 'home' })} title="Mini-aplicaciones sobre tu correo"><Icon name="grid" size={14} /> Views</button>
          {/if}
          {#if !views.screen && app.openThread && views.panels.length && !views.dockOpen}
            <button class="tabnew end" onclick={() => views.toggleDock(true)} title="Mostrar las Views de la conversación"><Icon name="grid" size={14} /> Mostrar el panel</button>
          {/if}
        </div>
        <div class="panel veiled" class:second={!!views.screen}>
          {#if views.screen}
            <Views />
          {/if}
          <div class="split" hidden={!!views.screen} bind:this={split} style:--lw={`${listWidth}px`}>
            <ThreadList />
            <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
            <div
              class="resz"
              class:drag={dragging}
              role="separator"
              aria-orientation="vertical"
              aria-valuemin={LW_MIN}
              aria-valuemax={LW_MAX}
              aria-valuenow={listWidth}
              tabindex="0"
              aria-label="Cambiar el ancho de la lista. Usa las flechas izquierda y derecha."
              onpointerdown={onResizeDown}
              onpointermove={onResizeMove}
              onpointerup={() => (dragging = false)}
              onpointercancel={() => (dragging = false)}
              onkeydown={onResizeKey}
            ></div>
            <Reader />
          </div>
        </div>
      </section>
      {#if ai.askOpen}<Ask />{:else if app.personOpen}<PersonPanel />{:else if !views.screen && app.openThread && views.panels.length && views.dockOpen}<ViewDock />{/if}
    </div>
  {/if}

  <StatusBar />
  <Approvals />
</div>

{#if look.panelOpen}<AppearancePanel />{/if}
{#if app.paletteOpen}<CommandPalette />{/if}
{#if ui.prefs}<Preferences />{/if}
{#if ui.addAccount}<AddAccount />{/if}
<Menu />
<ViewConsent />
<ConfirmDialog />
<SyncIntro />
{#if app.toast}
  <div class="toast" class:bad={app.toast.bad} role={app.toast.bad ? 'alert' : 'status'}>
    {app.toast.text}
    {#if app.toast.undo}<button onclick={() => app.undo()}><span>Deshacer</span> <kbd>{UNDO_KEY}</kbd></button>{/if}
  </div>
{/if}

<style>
  .app {
    position: relative;
    height: 100%;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: var(--hh) minmax(0, 1fr) var(--status);
  }
  .main {
    position: relative;
    z-index: 1;
    display: flex;
    min-height: 0;
    min-width: 0;
    padding-right: 8px;
    gap: 8px;
  }
  .work {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .tabs {
    display: flex;
    align-items: flex-end;
    gap: 2px;
    height: 34px;
    flex: none;
  }
  /* Pestaña plana: la activa es la misma superficie que el panel */
  .tab {
    display: flex;
    align-items: center;
    gap: 7px;
    height: 34px;
    max-width: 320px;
    padding: 0 14px 0 12px;
    border-radius: 10px 10px 0 0;
    background-color: var(--bg1);
    color: var(--ink);
    font-weight: 600;
  }
  .tab :global(svg) {
    color: var(--acc);
  }
  .tab h1 {
    font: inherit;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tcount {
    color: var(--mut);
    font-size: 12.5px;
    font-weight: 400;
    font-variant-numeric: tabular-nums;
  }
  .tab .ib {
    width: 22px;
    height: 22px;
    margin-right: -6px;
  }
  .tab .ib :global(svg) {
    color: inherit;
  }
  .tabnew {
    display: flex;
    align-items: center;
    gap: 5px;
    height: 28px;
    padding: 0 9px;
    margin: 0 0 2px 4px;
    color: var(--ink2);
    opacity: 0.75;
    white-space: nowrap;
  }
  .tabnew.end {
    margin-left: auto;
  }
  .tabnew:hover {
    opacity: 1;
  }
  .tab:not(.on) {
    cursor: pointer;
    background-color: transparent;
    font-weight: 400;
    color: var(--ink2);
  }
  .tab:not(.on) .ib,
  .tab:not(.on) .tcount {
    display: none;
  }
  .split[hidden] {
    display: none;
  }
  .panel {
    flex: 1;
    min-height: 0;
    display: flex;
    overflow: hidden;
    margin-bottom: 6px;
    background-color: var(--bg1);
    border-radius: 0 var(--r3) var(--r3) var(--r3);
  }
  .split {
    position: relative;
    overflow: hidden;
    display: flex;
    flex: 1;
    min-width: 0;
    min-height: 0;
  }
  .resz {
    width: 9px;
    flex: none;
    cursor: col-resize;
    position: relative;
    border-radius: 4px;
    touch-action: none;
  }
  .resz::after {
    content: '';
    position: absolute;
    left: 3px;
    top: 0;
    bottom: 0;
    width: 3px;
    background: transparent;
  }
  .resz:hover::after,
  .resz:focus-visible::after,
  .resz.drag::after {
    background: var(--acc);
  }
  .boot {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: center;
    justify-content: center;
    color: var(--ink2);
    text-align: center;
    padding: 24px;
  }
  .toast {
    position: fixed;
    left: 50%;
    bottom: 44px;
    transform: translateX(-50%);
    max-width: min(560px, 90vw);
    background: var(--ink);
    color: var(--bg2);
    padding: 8px 16px;
    border-radius: 999px;
    z-index: 100;
    box-shadow: var(--shadow2);
  }
  .toast button {
    margin: -2px -8px -2px 10px;
    padding: 2px 8px;
    border-radius: 999px;
    color: inherit;
    font-weight: 600;
  }
  .toast button span {
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .toast button:hover {
    background: color-mix(in srgb, var(--bg2) 18%, transparent);
  }
  .toast button:focus-visible {
    outline: 2px solid var(--bg2);
    outline-offset: 1px;
  }
  .toast kbd {
    margin-left: 4px;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    font-weight: 400;
    opacity: 0.7;
  }
  .toast.bad {
    background: var(--bad);
    border-radius: var(--r3);
  }
</style>
