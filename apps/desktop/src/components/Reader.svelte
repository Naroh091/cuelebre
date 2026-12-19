<script lang="ts">
  import { tick } from 'svelte';
  // Lectura del hilo abierto, con las acciones que hoy existen de verdad.
  import { app } from '../lib/app.svelte';
  import { compose } from '../lib/compose.svelte';
  import { folderIcon, folderName } from '../lib/format';
  import { KEYS } from '../lib/shortcuts';
  import { look } from '../lib/look.svelte';
  import { swipe } from '../lib/swipe';
  import { ui } from '../lib/ui.svelte';
  import Composer from './Composer.svelte';
  import DropZone from './DropZone.svelte';
  import Icon from './Icon.svelte';
  import MessageView from './MessageView.svelte';
  import QuickLook from './QuickLook.svelte';
  import QuickReplies from './QuickReplies.svelte';
  import ThreadSummary from './ThreadSummary.svelte';
  import ThreadLine from './ThreadLine.svelte';

  const t = $derived(app.openThread);
  // app.messages sigue en orden cronológico; solo se invierte al pintar.
  const read = $derived(app.messages.filter((m) => !compose.isEditing(m) && !(m.draftId !== null && app.outgoing.has(m.draftId))));
  const shown = $derived(look.look.order === 'recent' ? [...read].reverse() : read);
  /** El hilo es solo un borrador: lo que toca es seguir escribiéndolo. */
  const onlyDraft = $derived(app.messages.length > 0 && app.messages.every((m) => m.flags.draft) ? app.messages[app.messages.length - 1] : undefined);
  const replyFirst = $derived(look.look.order === 'recent');
  /** La línea temporal solo compensa a partir de tres mensajes. */
  const lined = $derived(!onlyDraft && shown.length > 2 && !app.messagesLoading && !app.messagesError);

  let body = $state<HTMLElement | null>(null);
  /** Mientras la lectura viaja a un mensaje pedido, no se deduce otro del desplazamiento. */
  let travelling = 0;
  let frame = 0;

  // Alguien ha pedido un mensaje (la línea temporal, la bandeja, el resumen): la lectura va hasta él.
  $effect(() => {
    const j = app.jump;
    const el = body;
    if (!j || !el) return;
    void tick().then(() => {
      const target = el.querySelector<HTMLElement>(`[data-mid="${j.id}"]`);
      if (!target) return;
      // El primero de la lista se enseña con lo que lleva encima (el resumen); los demás, arriba del todo.
      const first = el.querySelector('[data-mid]') === target;
      const top = first ? 0 : target.getBoundingClientRect().top - el.getBoundingClientRect().top + el.scrollTop - 6;
      clearTimeout(travelling);
      travelling = window.setTimeout(arrived, 700);
      el.scrollTo({ top, behavior: j.fast || matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
    });
  });

  /** El viaje ha acabado, o lo ha cortado quien lee al mover la rueda: vuelve a mandar el desplazamiento. */
  function arrived() {
    clearTimeout(travelling);
    travelling = 0;
  }

  /** El mensaje en el que se está es el último que ha llegado arriba; al final del todo, el último. */
  function follow() {
    if (travelling || frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      const el = body;
      if (!el) return;
      const all = [...el.querySelectorAll<HTMLElement>('[data-mid]')];
      if (!all.length) return;
      const edge = el.getBoundingClientRect().top + 72;
      let pick = all[0];
      for (const m of all) if (m.getBoundingClientRect().top <= edge) pick = m;
      if (el.scrollTop > 0 && el.scrollTop + el.clientHeight >= el.scrollHeight - 2) pick = all[all.length - 1];
      const id = Number(pick?.dataset.mid);
      if (id && id !== app.at) app.at = id;
    });
  }

  function moveMenu(e: MouseEvent) {
    const thread = t;
    if (!thread) return;
    ui.openMenu(
      e.currentTarget as HTMLElement,
      app
        .moveTargets(thread)
        .map((f) => ({ label: folderName(f), icon: folderIcon(f), run: () => void app.moveTo(thread, f) })),
      'Mover a',
    );
  }

  function moreMenu(e: MouseEvent) {
    const thread = t;
    if (!thread) return;
    ui.openMenu(e.currentTarget as HTMLElement, [
      { label: 'Marcar como no leído', icon: 'mail', hint: 'U', run: () => void app.toggleSeen(thread) },
      { label: app.personOpen ? 'Ocultar la ficha de la persona' : 'Ver la ficha de la persona', icon: 'user', run: () => (app.personOpen = !app.personOpen) },
    ]);
  }
</script>

<article use:swipe={() => (app.quick || compose.place === 'inline' || compose.place === 'panel' ? null : t)} class="reader veiled" aria-label="Lectura">
  {#if compose.place === 'parked'}
    <div class="parked" role="status">
      <Icon name="draft" /><span>Tienes un mensaje a medio escribir{compose.draft?.subject ? `: «${compose.draft.subject}»` : ''}.</span>
      <button class="btn sm" onclick={() => compose.resume()}>Volver al borrador</button>
      <button class="btn sm ghost" onclick={() => compose.close()}>Guardar y cerrar</button>
    </div>
  {/if}
  {#if compose.place === 'panel' && compose.draft}
    <div class="scroll full"><Composer draft={compose.draft} inline={false} /></div>
  {:else if !t}
    <div class="empty">
      <svg viewBox="0 0 24 24" width="44" height="44" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" aria-hidden="true"><path d="M3 6h18v12H3zM3 7l9 7 9-7" /></svg>
      <p><b>Elige una conversación</b></p>
      <p>Muévete por la lista con <kbd>J</kbd> y <kbd>K</kbd> o con las flechas.</p>
    </div>
  {:else}
    <header class="rhead">
      <h1 class="rsubj">{t.subject || '(sin asunto)'}</h1>
      <div class="rtools" role="toolbar" aria-label="Acciones sobre la conversación">
        <button class="ib" onclick={() => app.archive(t)} disabled={!app.archiveFolder(t.accountId)} aria-label="Archivar" title="Archivar (E)"><Icon name="archive" /></button>
        <button class="ib" onclick={() => app.trash(t)} aria-label="Eliminar" title={`Eliminar (${KEYS.trash})`}><Icon name="trash" /></button>
        <button class="ib" onclick={moveMenu} aria-haspopup="menu" aria-label="Mover a una carpeta" title="Mover a una carpeta (V)" id="movebtn"><Icon name="move" /></button>
        <button class="ib star" onclick={() => app.toggleFlag(t)} aria-pressed={t.flaggedCount > 0} aria-label={t.flaggedCount > 0 ? 'Quitar de destacados' : 'Destacar'} title="Destacar (S)">
          <Icon name="star" filled={t.flaggedCount > 0} />
        </button>
        <button class="ib" onclick={moreMenu} aria-haspopup="menu" aria-label="Más acciones" title="Más acciones"><Icon name="dots" /></button>
        <span class="sep"></span>
        {#if onlyDraft}
          <button class="btn pri" onclick={() => compose.edit(onlyDraft)} disabled={compose.opening}><Icon name={compose.opening ? 'sync' : 'draft'} spin={compose.opening} /> Seguir escribiendo</button>
        {:else}
          <button class="ib" onclick={() => compose.respondLast('forward')} aria-label="Reenviar" title="Reenviar (F)"><Icon name="forward" /></button>
          <button class="ib" onclick={() => compose.respondLast('replyAll')} aria-label="Responder a todos" title={`Responder a todos (${KEYS.replyAll})`}><Icon name="replyall" /></button>
          <button class="btn pri" onclick={() => compose.respondLast('reply')} title={`Responder (${KEYS.reply})`}><Icon name="reply" /> Responder</button>
        {/if}
      </div>
    </header>
    <div class="rwrap">
    <div class="rbody scroll" bind:this={body} onscroll={follow} onscrollend={arrived} onwheel={arrived}>
      {#if app.messagesLoading}
        <p class="state" role="status"><Icon name="sync" size={14} spin /> Cargando mensajes…</p>
      {:else if app.messagesError}
        <div class="note warn" role="alert">
          <Icon name="alert" /><span><b>No se ha podido abrir la conversación.</b> {app.messagesError}</span>
          <button class="btn sm" onclick={() => app.retryOpen()}>Reintentar</button>
        </div>
      {:else}
        {#if !onlyDraft && read.length}<ThreadSummary thread={t} />{/if}
        {#if replyFirst && compose.place === 'inline' && compose.draft}
          <Composer draft={compose.draft} inline first />
        {/if}
        {#each shown as m (m.id)}
          <MessageView message={m} many={shown.length > 1} />
        {:else}
          <p class="state">Esta conversación no tiene mensajes en este equipo.</p>
        {/each}
        {#if !onlyDraft && read.length && compose.place !== 'inline'}<QuickReplies thread={t} />{/if}
        {#if !replyFirst && compose.place === 'inline' && compose.draft}
          <Composer draft={compose.draft} inline />
        {/if}
      {/if}
    </div>
    {#if lined}<ThreadLine messages={shown} chrono={read} />{/if}
    </div>
    <QuickLook />
  {/if}
  {#if compose.place === 'inline' || compose.place === 'panel'}<DropZone />{/if}
</article>

<style>
  .reader {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    background-color: var(--bg2);
    box-shadow: -1px 0 0 var(--line2);
    position: relative;
    container: lectura / inline-size;
  }
  .rhead {
    display: flex;
    align-items: flex-start;
    gap: 18px;
    padding: 16px 18px 4px 26px;
    flex: none;
  }
  .rtools {
    display: flex;
    align-items: center;
    gap: 2px;
    flex: none;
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
  .rwrap {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .rbody {
    flex: 1;
    min-width: 0;
    padding: 4px 26px 26px;
  }
  /* El texto no se estira con la ventana: una hoja de ancho cómodo, pegada al asunto */
  .rbody > :global(*) {
    max-width: 860px;
  }
  .rsubj {
    flex: 1;
    min-width: 0;
    font: 600 21px/1.28 var(--subject);
    letter-spacing: -0.005em;
    padding-top: 2px;
    text-wrap: pretty;
    overflow-wrap: anywhere;
  }
  .state {
    display: flex;
    gap: 8px;
    align-items: center;
    color: var(--mut);
    padding: 14px 4px;
    /* Solo aparece si la carga tarda: al pasar de un correo a otro no debe parpadear */
    animation: late 0.01s 0.3s backwards;
  }
  @keyframes late {
    from {
      opacity: 0;
    }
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
    margin-left: 6px;
  }
  .empty svg {
    color: var(--line);
    margin-bottom: 8px;
  }
  /* En un panel estrecho las acciones pasan a su propia línea, encima del asunto */
  @container lectura (max-width: 700px) {
    .rhead {
      flex-direction: column-reverse;
      gap: 8px;
      padding: 10px 18px 2px 20px;
    }
    .rtools {
      margin-left: -7px;
    }
    .rbody {
      padding-left: 20px;
      padding-right: 18px;
    }
  }
</style>
