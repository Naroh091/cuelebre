<script lang="ts">
  // Carril izquierdo: cuentas reales y sus carpetas, ordenadas por papel y con el contador de no leídos.
  import { app } from '../lib/app.svelte';
  import { compose } from '../lib/compose.svelte';
  import type { Account } from '../lib/api';
  import { accountColor, folderIcon, folderName } from '../lib/format';
  import { ui } from '../lib/ui.svelte';
  import Icon from './Icon.svelte';

  const v = $derived(app.view);
  const unified = $derived(v.kind === 'folder' && v.accountId === null);

  function isCurrent(accountId: string, folderId: number, inbox: boolean) {
    return v.kind === 'folder' && v.accountId === accountId && (v.folderId === folderId || (v.folderId === null && inbox));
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
  <button class="btn pri compose" onclick={() => compose.startNew()} title="Escribir un mensaje nuevo (C)">
    <Icon name="draft" /> Redactar <kbd>C</kbd>
  </button>

  {#if app.accounts.length > 1}
    <button class="nav" aria-current={unified} onclick={() => app.go({ kind: 'folder', accountId: null, folderId: null })}>
      <Icon name="inbox" /><span>Todas las cuentas</span>
      {#if app.inboxUnread}<span class="n">{app.inboxUnread}</span>{/if}
    </button>
  {/if}

  {#each app.accounts as a, i (a.id)}
    <div class="acc">
      <h2 title={a.displayName}>
        <i class="acc-dot" style:--dot={accountColor(i)}></i><span>{a.email}</span>
      </h2>
      <button class="ib more" onclick={(e) => accountMenu(e, a)} aria-haspopup="menu" aria-label={`Opciones de la cuenta ${a.email}`} title="Opciones de la cuenta">
        <Icon name="chev" size={14} />
      </button>
    </div>
    {#each app.sortedFolders(a.id) as f (f.id)}
      <button class="nav" aria-current={isCurrent(a.id, f.id, f.role === 'inbox')} onclick={() => app.go({ kind: 'folder', accountId: a.id, folderId: f.id })} title={f.path}>
        <Icon name={folderIcon(f)} /><span>{folderName(f)}</span>
        {#if f.unread}<span class="n" aria-label={`${f.unread} sin leer`}>{f.unread}</span>{/if}
      </button>
    {:else}
      <p class="none">Aún no hay carpetas. Aparecerán al terminar la primera sincronización.</p>
    {/each}
  {/each}
</nav>

<style>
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
    display: flex;
    align-items: center;
    gap: 7px;
    font: 500 12px var(--ui);
    color: var(--ink2);
  }
  .acc h2 span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .more {
    width: 20px;
    height: 20px;
    margin-bottom: -2px;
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
