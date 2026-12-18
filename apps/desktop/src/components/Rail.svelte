<script lang="ts">
  // Carril izquierdo: cuentas reales y sus carpetas, ordenadas por papel y con el contador de no leídos.
  import { views } from '../lib/views.svelte';
  import { app } from '../lib/app.svelte';
  import { compose } from '../lib/compose.svelte';
  import type { Account } from '../lib/api';
  import { accountColor, folderIcon, folderName } from '../lib/format';
  import { ui } from '../lib/ui.svelte';
  import { KEYS } from '../lib/shortcuts';
  import { settings } from '../lib/settings.svelte';
  import Icon from './Icon.svelte';

  // Buzones plegados, recordados por cuenta. Sin almacenamiento, el plegado dura lo que la sesión.
  const FOLD_KEY = 'cuelebre.barra.plegadas';
  function storedFolded(): string[] {
    try {
      const raw = JSON.parse(localStorage.getItem(FOLD_KEY) ?? '[]');
      return Array.isArray(raw) ? raw.filter((x): x is string => typeof x === 'string') : [];
    } catch {
      return [];
    }
  }
  let folded = $state<string[]>(storedFolded());

  function toggleFold(id: string) {
    folded = folded.includes(id) ? folded.filter((x) => x !== id) : [...folded, id];
    try {
      localStorage.setItem(FOLD_KEY, JSON.stringify(folded));
    } catch {
      // Sin almacenamiento, el plegado dura lo que la sesión.
    }
  }

  const v = $derived(app.view);
  const pinned = $derived(views.pages.filter((p) => p.pinned));
  const unified = $derived(!views.screen && v.kind === 'folder' && v.accountId === null);

  function isCurrent(accountId: string, folderId: number, inbox: boolean) {
    return !views.screen && v.kind === 'folder' && v.accountId === accountId && (v.folderId === folderId || (v.folderId === null && inbox));
  }

  function inboxUnread(accountId: string) {
    return app.sortedFolders(accountId).find((f) => f.role === 'inbox')?.unread ?? 0;
  }
  // La vista actual pertenece a esta cuenta (aunque su carpeta esté oculta por el plegado).
  function isActiveAccount(accountId: string) {
    return v.kind === 'folder' && v.accountId === accountId;
  }

  function accountMenu(e: MouseEvent, a: Account) {
    ui.openMenu(
      e.currentTarget as HTMLElement,
      [
        { label: 'Añadir otra cuenta de Gmail', icon: 'plus', run: () => void app.addGmail() },
        {
          label: 'Quitar esta cuenta de este equipo',
          icon: 'trash',
          danger: true,
          run: () =>
            ui.ask(
              `¿Quitar ${a.email} de este equipo?`,
              'Se borran de este equipo el correo guardado de la cuenta y sus credenciales. En el servidor no se borra nada: puedes volver a añadirla cuando quieras.',
              'Quitar la cuenta',
              () => void app.removeAccount(a.id),
            ),
        },
      ].filter((i) => i.icon !== 'plus' || app.canAddGmail),
      a.email,
    );
  }
</script>

<nav class="rail scroll" aria-label="Cuentas y carpetas">
  <button class="btn pri compose" onclick={() => compose.startNew()} title={`Escribir un mensaje nuevo (${KEYS.new})`}>
    <Icon name="draft" /> Redactar <kbd>{KEYS.new}</kbd>
  </button>

  {#if app.accounts.length > 1}
    <button class="nav" aria-current={unified} onclick={() => app.go({ kind: 'folder', accountId: null, folderId: null })}>
      <Icon name="inbox" /><span>Todas las cuentas</span>
      {#if app.inboxUnread}<span class="n">{app.inboxUnread}</span>{/if}
    </button>
  {/if}

  {#if settings.values.savedSearches.length}
    <div class="acc"><h2 class="plain">Búsquedas</h2></div>
    <div class="folders">
      {#each settings.values.savedSearches as q (q)}
        <div class="saved">
          <button class="nav" aria-current={!views.screen && app.view.kind === 'search' && app.view.query === q} onclick={() => app.go({ kind: 'search', query: q })} title={q}><Icon name="search" /><span>{q}</span></button>
          <button class="ib drop" onclick={() => settings.set('savedSearches', settings.values.savedSearches.filter((x) => x !== q))} aria-label={`Quitar la búsqueda guardada ${q}`} title="Quitar"><Icon name="x" size={12} /></button>
        </div>
      {/each}
    </div>
  {/if}

  {#if pinned.length}
    <div class="acc"><h2 class="plain">Views</h2></div>
    <div class="folders">
      {#each pinned as v (v.id)}
        <button class="nav" aria-current={views.screen?.kind === 'page' && views.screen.id === v.id} onclick={() => (views.screen = { kind: 'page', id: v.id })} title={v.manifest.description}>
          <Icon name="grid" /><span>{v.manifest.name}</span>
          {#if v.badge}<span class="n">{v.badge}</span>{/if}
        </button>
      {/each}
    </div>
  {/if}

  {#each app.accounts as a, i (a.id)}
    {@const closed = folded.includes(a.id)}
    <div class="acc" class:active={closed && isActiveAccount(a.id)}>
      <h2 title={a.displayName}>
        <button class="fold" onclick={() => toggleFold(a.id)} aria-expanded={!closed} aria-controls={`carpetas-${a.id}`} title={closed ? 'Mostrar las carpetas' : 'Ocultar las carpetas'}>
          <span class="chev" class:closed><Icon name="chev" size={14} /></span>
          <i class="acc-dot" style:--dot={accountColor(i)}></i><span class="mail">{a.email}</span>
          {#if closed && inboxUnread(a.id)}<span class="n" aria-label={`${inboxUnread(a.id)} sin leer en la bandeja de entrada`}>{inboxUnread(a.id)}</span>{/if}
        </button>
      </h2>
      <button
        class="ib more"
        class:open={ui.menu?.anchor?.dataset.acc === a.id}
        data-acc={a.id}
        onclick={(e) => accountMenu(e, a)}
        aria-haspopup="menu"
        aria-label={`Opciones de la cuenta ${a.email}`}
        title="Opciones de la cuenta"
      >
        <Icon name="dots" size={16} />
      </button>
    </div>
    <div class="folders" id={`carpetas-${a.id}`} hidden={closed}>
      {#each app.sortedFolders(a.id) as f (f.id)}
        <button class="nav" aria-current={isCurrent(a.id, f.id, f.role === 'inbox')} onclick={() => app.go({ kind: 'folder', accountId: a.id, folderId: f.id })} title={f.path}>
          <Icon name={folderIcon(f)} /><span>{folderName(f)}</span>
          {#if f.unread}<span class="n" aria-label={`${f.unread} sin leer`}>{f.unread}</span>{/if}
        </button>
      {:else}
        <p class="none">Aún no hay carpetas. Aparecerán al terminar la primera sincronización.</p>
      {/each}
    </div>
  {/each}
</nav>

<style>
  h2.plain {
    padding: 2px 8px;
    font: 600 12.5px var(--ui);
    color: var(--mut);
  }
  .saved {
    display: flex;
    align-items: center;
  }
  .saved .nav {
    flex: 1;
    min-width: 0;
  }
  .saved .drop {
    width: 22px;
    height: 22px;
    opacity: 0;
  }
  .saved:hover .drop,
  .saved .drop:focus-visible {
    opacity: 1;
  }
  .rail {
    width: var(--rail);
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 2px 4px 6px 10px;
  }
  .compose {
    margin: 2px 4px 14px;
    justify-content: center;
    padding: 7px 12px;
    border-radius: var(--r2);
    flex: none;
  }
  .compose kbd {
    border-color: color-mix(in srgb, var(--acc-ink) 45%, transparent);
    background: none;
    color: inherit;
  }
  .acc {
    display: flex;
    align-items: flex-end;
    gap: 2px;
    padding: 24px 2px 7px 8px;
  }
  .acc h2 {
    flex: 1;
    min-width: 0;
    font: 500 12px var(--ui);
    color: var(--ink2);
  }
  .fold {
    display: flex;
    align-items: center;
    gap: 5px;
    width: 100%;
    min-width: 0;
    padding: 2px 2px 2px 0;
    border-radius: var(--r1, 4px);
    text-align: left;
    color: inherit;
    font: inherit;
  }
  .fold:hover {
    color: var(--ink);
  }
  .acc.active .fold {
    color: var(--ink);
    font-weight: 600;
  }
  .chev {
    display: flex;
    flex: none;
    transition: transform 0.15s ease;
  }
  .chev.closed {
    transform: rotate(-90deg);
  }
  @media (prefers-reduced-motion: reduce) {
    .chev {
      transition: none;
    }
  }
  .mail {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .fold .n {
    font-weight: 400;
    padding-left: 4px;
  }
  .folders {
    display: flex;
    flex-direction: column;
  }
  .folders[hidden] {
    display: none;
  }
  /* Lo secundario aparece al pasar el ratón o al enfocar; ocupa su sitio siempre, así no hay saltos. */
  .more {
    width: 20px;
    height: 20px;
    margin-bottom: -2px;
    opacity: 0;
  }
  .acc:hover .more,
  .acc:focus-within .more,
  .more:focus-visible,
  .more.open {
    opacity: 1;
  }
  .nav {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    flex: none;
    padding: 3px 8px;
    text-align: left;
    color: var(--ink2);
  }
  .nav:hover {
    background: var(--bg3);
  }
  .nav > span:not(.n) {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .nav[aria-current='true'] {
    background: var(--bg1);
    color: var(--ink);
    font-weight: 600;
  }
  .nav[aria-current='true'] :global(svg) {
    color: var(--acc);
  }
  .n {
    margin-left: auto;
    flex: none;
    font-size: 12px;
    color: var(--ink2);
    font-variant-numeric: tabular-nums;
  }
  .none {
    padding: 2px 8px;
    font-size: 12.5px;
    color: var(--mut);
  }
  :global(:root[data-density='compacta']) .nav {
    padding: 1.5px 8px;
  }
  :global(:root[data-density='compacta']) .acc {
    padding-top: 13px;
    padding-bottom: 4px;
  }
</style>
