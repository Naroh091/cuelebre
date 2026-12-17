<script lang="ts">
  // Lectura del hilo abierto, con las acciones que hoy existen de verdad.
  import { app } from '../lib/app.svelte';
  import { compose } from '../lib/compose.svelte';
  import { accountColor, folderIcon, folderName } from '../lib/format';
  import { look } from '../lib/look.svelte';
  import { ui } from '../lib/ui.svelte';
  import Composer from './Composer.svelte';
  import Icon from './Icon.svelte';
  import MessageView from './MessageView.svelte';

  const t = $derived(app.openThread);
  const account = $derived(t ? app.account(t.accountId) : null);
  // app.messages sigue en orden cronológico; solo se invierte al pintar.
  const shown = $derived(look.look.order === 'recent' ? [...app.messages].reverse() : app.messages);
  const replyFirst = $derived(look.look.order === 'recent');

  function moveMenu(e: MouseEvent) {
    const thread = t;
    if (!thread) return;
    const current = app.viewFolder?.id;
    ui.openMenu(
      e.currentTarget as HTMLElement,
      app
        .sortedFolders(thread.accountId)
        .filter((f) => f.id !== current && f.role !== 'flagged' && f.role !== 'important' && f.role !== 'drafts' && f.role !== 'sent')
        .map((f) => ({ label: folderName(f), icon: folderIcon(f), run: () => void app.moveTo(thread, f) })),
      'Mover a',
    );
  }
</script>

<article class="reader veiled" aria-label="Lectura">
  {#if compose.place === 'parked'}
    <div class="parked" role="status">
      <Icon name="draft" /><span>Tienes un mensaje a medio escribir{compose.draft?.subject ? `: «${compose.draft.subject}»` : ''}.</span>
      <button class="btn sm" onclick={() => compose.resume()}>Volver al borrador</button>
      <button class="btn sm ghost" onclick={() => compose.discard()}>Descartar</button>
    </div>
  {/if}
  {#if compose.place === 'panel' && compose.draft}
    <div class="scroll full"><Composer draft={compose.draft} inline={false} /></div>
  {:else if !t}
    <div class="empty">
      <svg viewBox="0 0 24 24" width="44" height="44" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" aria-hidden="true"><path d="M3 6h18v12H3zM3 7l9 7 9-7" /></svg>
      <p><b>Elige una conversación</b></p>
      <p>Muévete por la lista con <kbd>J</kbd> y <kbd>K</kbd> o con las flechas, y abre con <kbd>Intro</kbd>.</p>
    </div>
  {:else}
    <div class="rtools" role="toolbar" aria-label="Acciones sobre la conversación">
      <button class="btn sm pri" onclick={() => compose.respondLast('reply')} title="Responder (R)"><Icon name="reply" /> Responder</button>
      <button class="ib" onclick={() => compose.respondLast('replyAll')} aria-label="Responder a todos" title="Responder a todos (A)"><Icon name="replyall" /></button>
      <button class="ib" onclick={() => compose.respondLast('forward')} aria-label="Reenviar" title="Reenviar (F)"><Icon name="forward" /></button>
      <span class="sep"></span>
      <button class="ib" onclick={() => app.archive(t)} disabled={!app.archiveFolder(t.accountId)} aria-label="Archivar" title="Archivar (E)"><Icon name="archive" /></button>
      <button class="ib" onclick={() => app.trash(t)} aria-label="Enviar a la papelera" title="Enviar a la papelera (#)"><Icon name="trash" /></button>
      <button class="ib" onclick={moveMenu} aria-haspopup="menu" aria-label="Mover a una carpeta" title="Mover a una carpeta (V)" id="movebtn"><Icon name="move" /></button>
      <span class="sep"></span>
      <button class="ib" onclick={() => app.toggleSeen(t)} aria-label="Marcar como no leído" title="Marcar como no leído (U)"><Icon name="mail" /></button>
      <button class="ib star" onclick={() => app.toggleFlag(t)} aria-pressed={t.flaggedCount > 0} aria-label={t.flaggedCount > 0 ? 'Quitar de destacados' : 'Destacar'} title="Destacar (S)">
        <Icon name="star" filled={t.flaggedCount > 0} />
      </button>
      <span class="sp"></span>
      <button class="ib" onclick={() => (app.personOpen = !app.personOpen)} aria-pressed={app.personOpen} aria-label="Ver la ficha de la persona" title="Ficha de la persona"><Icon name="user" /></button>
    </div>
    <div class="rbody scroll">
      <h1 class="rsubj">{t.subject || '(sin asunto)'}</h1>
      {#if account}
        <p class="meta">
          <i class="acc-dot" style:--dot={accountColor(app.accountIndex(t.accountId))}></i>{account.email}
          <span>· {t.messageCount} {t.messageCount === 1 ? 'mensaje' : 'mensajes'}</span>
        </p>
      {/if}
      {#if app.messagesLoading}
        <p class="state" role="status"><Icon name="sync" size={14} spin /> Cargando mensajes…</p>
      {:else if app.messagesError}
        <div class="note warn" role="alert">
          <Icon name="alert" /><span><b>No se ha podido abrir la conversación.</b> {app.messagesError}</span>
          <button class="btn sm" onclick={() => app.retryOpen()}>Reintentar</button>
        </div>
      {:else}
        {#if replyFirst && compose.place === 'inline' && compose.draft}
          <Composer draft={compose.draft} inline first />
        {/if}
        {#each shown as m (m.id)}
          <MessageView message={m} />
        {:else}
          <p class="state">Esta conversación no tiene mensajes en este equipo.</p>
        {/each}
        {#if !replyFirst && compose.place === 'inline' && compose.draft}
          <Composer draft={compose.draft} inline />
        {/if}
      {/if}
    </div>
  {/if}
</article>

<style>
  .reader {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    background-color: var(--bg2);
  }
  .rtools {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 8px 12px 2px;
    flex: none;
  }
  .sp {
    flex: 1;
  }
  .sep {
    width: 1px;
    height: 18px;
    background: var(--line);
    margin: 0 4px;
  }
  .star[aria-pressed='true'] {
    background: none;
    color: var(--star);
  }
  .rbody {
    flex: 1;
    padding: 12px 22px 26px;
  }
  .rsubj {
    font: 600 23px/1.2 var(--serif);
    letter-spacing: 0.005em;
    margin-bottom: 8px;
  }
  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--mut);
    font-size: 12.5px;
    margin-bottom: 10px;
  }
  .state {
    display: flex;
    gap: 8px;
    align-items: center;
    color: var(--mut);
    padding: 14px 4px;
  }
  .parked {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
    margin: 8px 12px 0;
    padding: 6px 8px 6px 12px;
    border-radius: var(--r2);
    background: var(--acc-soft);
    color: var(--acc-text);
  }
  .parked span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .parked .ghost {
    border-color: transparent;
    background: none;
    color: inherit;
  }
  .full {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .rtools .btn {
    margin-right: 4px;
  }
  .empty svg {
    color: var(--line);
    margin-bottom: 8px;
  }
</style>
