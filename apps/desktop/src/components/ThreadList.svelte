<script lang="ts">
  // Lista de conversaciones. Carga por páginas al acercarse al final; no está virtualizada.
  import { app, threadKey } from '../lib/app.svelte';
  import Icon from './Icon.svelte';
  import ThreadRow from './ThreadRow.svelte';

  let list = $state<HTMLDivElement>();
  const showAccount = $derived(app.accounts.length > 1 && (app.view.kind === 'search' || app.view.accountId === null));
  const count = $derived(app.threads.length);
  /** Alguna de las cuentas que se están mirando sigue trayendo correo. */
  const arriving = $derived.by(() => {
    const v = app.view;
    if (v.kind !== 'folder') return false;
    return app.accounts.some((a) => (v.accountId === null || a.id === v.accountId) && app.status[a.id]?.state === 'syncing');
  });

  function onScroll() {
    if (list && list.scrollTop + list.clientHeight > list.scrollHeight - 320) void app.loadMore();
  }

  // El cursor del teclado siempre queda a la vista y recibe el foco si la lista ya lo tenía.
  $effect(() => {
    void app.cursorKey;
    const row = list?.querySelector<HTMLElement>('[data-cursor]');
    if (!row) return;
    row.scrollIntoView({ block: 'nearest' });
    if (list?.contains(document.activeElement) && document.activeElement !== row) row.focus({ preventScroll: true });
  });

  // Si la primera página no llena la lista, se pide la siguiente.
  $effect(() => {
    void app.threads.length;
    if (list && app.hasMore && !app.loading && list.scrollHeight <= list.clientHeight) void app.loadMore();
  });
</script>

<div class="listcol">
  <div class="lhead">
    <h1 title={app.title}>{app.title}</h1>
    {#if !app.loading && !app.listError}
      <span class="lcount" title={`${count} ${count === 1 ? 'conversación cargada' : 'conversaciones cargadas'}`}>{count}{app.hasMore ? '+' : ''}</span>
    {/if}
    {#if app.view.kind === 'search'}
      <button class="ib" onclick={() => app.go({ kind: 'folder', accountId: null, folderId: null })} aria-label="Cerrar la búsqueda y volver a la bandeja" title="Cerrar la búsqueda"><Icon name="x" /></button>
    {/if}
  </div>
  <div class="list scroll" bind:this={list} onscroll={onScroll} role="listbox" aria-label={`Conversaciones de ${app.title}`} aria-busy={app.loading}>
    {#if app.loading}
      {#each { length: 7 } as _, i (i)}
        <div class="skel" aria-hidden="true"><i></i><span><b></b><b></b><b></b></span></div>
      {/each}
      <p class="sr" role="status">Cargando conversaciones…</p>
    {:else if app.listError}
      <div class="empty" role="alert">
        <p><b>No se ha podido cargar la lista.</b></p>
        <p>{app.listError}</p>
        <p><button class="btn sm" onclick={() => app.loadList()}>Reintentar</button></p>
      </div>
    {:else if !count}
      <div class="empty">
        {#if app.view.kind === 'search'}
          <p><b>Nada coincide con tu búsqueda.</b></p>
          <p>Prueba con otras palabras o con el nombre de quien te escribió.</p>
        {:else if arriving}
          <p role="status"><b>Estamos trayendo tu correo.</b></p>
          <p>Los mensajes de esta carpeta aparecerán aquí según lleguen.</p>
        {:else}
          <p><b>Aquí no hay nada.</b></p>
          <p>Cuando llegue correo a esta carpeta, lo verás aquí.</p>
        {/if}
      </div>
    {:else}
      {#each app.threads as t (threadKey(t))}
        <ThreadRow thread={t} open={threadKey(t) === app.openKey} cursor={threadKey(t) === app.cursorKey} {showAccount} />
      {/each}
      {#if app.loadingMore}
        <p class="more" role="status"><Icon name="sync" size={13} spin /> Cargando más…</p>
      {:else if !app.hasMore && count > 12}
        <p class="more">No hay más conversaciones.</p>
      {/if}
    {/if}
  </div>
</div>

<style>
  .listcol {
    width: var(--lw, 352px);
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
  }
  .lhead {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 10px 8px 6px 12px;
    min-height: 42px;
  }
  h1 {
    font: 600 17px var(--serif);
    letter-spacing: 0.005em;
    max-width: 78%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lcount {
    color: var(--mut);
    font-size: 12.5px;
    font-variant-numeric: tabular-nums;
    margin-right: auto;
  }
  .lhead .ib {
    width: 28px;
    height: 28px;
  }
  .list {
    flex: 1;
    padding: 0 6px 8px;
    display: flex;
    flex-direction: column;
  }
  .list > :global(*) {
    flex: none;
  }
  .more {
    display: flex;
    gap: 6px;
    align-items: center;
    justify-content: center;
    padding: 12px;
    color: var(--mut);
    font-size: 12.5px;
  }
  /* Esqueleto de carga con la misma geometría que una fila */
  .skel {
    display: grid;
    grid-template-columns: 32px minmax(0, 1fr);
    gap: 0 10px;
    padding: 12px 8px 12px 6px;
  }
  .skel i {
    width: 32px;
    height: 32px;
    border-radius: 50%;
    background: var(--bg3);
  }
  .skel span {
    display: grid;
    gap: 8px;
  }
  .skel b {
    height: 9px;
    border-radius: 5px;
    background: var(--bg3);
    animation: pulse 1.4s ease-in-out infinite;
  }
  .skel b:nth-child(1) {
    width: 42%;
  }
  .skel b:nth-child(2) {
    width: 78%;
  }
  .skel b:nth-child(3) {
    width: 60%;
  }
  @keyframes pulse {
    50% {
      opacity: 0.45;
    }
  }
</style>
