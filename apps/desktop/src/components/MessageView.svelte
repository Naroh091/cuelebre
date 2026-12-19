<script lang="ts">
  // Un mensaje del hilo: cabecera que pliega y despliega, destinatarios, adjuntos y cuerpo.
  import { app } from '../lib/app.svelte';
  import { compose, type ComposeMode } from '../lib/compose.svelte';
  import type { Address, Message } from '../lib/api';
  import { accountColor, addrName, fullTime, initials, msgTime, shortName } from '../lib/format';
  import Attachments from './Attachments.svelte';
  import { messageItems } from '../lib/msgmenu';
  import { ui } from '../lib/ui.svelte';
  import Icon from './Icon.svelte';
  import MessageBody from './MessageBody.svelte';

  /** `many`: el hilo tiene más mensajes, y cada persona se distingue por su color. */
  let { message: m, many = false }: { message: Message; many?: boolean } = $props();

  const open = $derived(app.expanded.has(m.id));
  const from = $derived(m.from[0]);
  const fromName = $derived(from ? (app.isSelf(from) ? 'Tú' : addrName(from)) : 'Remitente desconocido');
  const short = (list: Address[]) => list.map((a) => (app.isSelf(a) ? 'ti' : shortName(a))).join(', ');
  const mailbox = $derived(app.openThread ? app.account(app.openThread.accountId) : null);
  // «ti» va primero, seguido del buzón en el que ha entrado el mensaje, para que no se corte si hay poco sitio.
  const toMe = $derived(m.to.some((a) => app.isSelf(a)));
  const others = $derived(short(m.to.filter((a) => !app.isSelf(a))));
  const files = $derived(m.attachments.filter((a) => !a.inline));

  function respond(mode: Exclude<ComposeMode, 'new'>) {
    const t = app.openThread;
    if (t) compose.respond(mode, t, m);
  }

  /** Lo que se puede hacer con este correo y no con el hilo entero. Sale del botón o del botón derecho sobre la cabecera. */
  function menu(e: MouseEvent) {
    const t = app.openThread;
    if (!t || m.flags.draft) return;
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    if (e.type === 'contextmenu' && (e.clientX || e.clientY)) ui.openMenuAt(e.clientX, e.clientY, el, messageItems(t, m));
    else ui.openMenu(el, messageItems(t, m));
  }

  function toggle() {
    if (open) app.expanded.delete(m.id);
    else app.expanded.add(m.id);
  }
</script>

<section class="msg" class:open class:pc={many} class:at={many && app.at === m.id} style:--h={many ? app.hue(from?.email) : undefined} data-mid={m.id} aria-label={`Mensaje de ${fromName}, ${msgTime(m.date)}`}>
  <button class="mh" onclick={toggle} oncontextmenu={menu} aria-expanded={open}>
    <span class="av" class:lg={open} aria-hidden="true">{initials(from)}</span>
    <span class="mm">
      <span class="who">{fromName}</span>
      {#if open}
        {#if from && !app.isSelf(from)}<span class="mail">{from.email}</span>{/if}
        <span class="to">Para {#if toMe}ti{#if mailbox}&nbsp;<span class="box">(buzón {#if app.accounts.length > 1}<i class="acc-dot" style:--dot={accountColor(app.accountIndex(mailbox.id))}></i>{' '}{/if}{mailbox.email})</span>{/if}{#if others}, {others}{/if}{:else}{others || 'destinatarios ocultos'}{/if}{#if m.cc.length}, con copia a {short(m.cc)}{/if}</span>
      {:else}
        <span class="to">{m.snippet}</span>
      {/if}
    </span>
    {#if m.flags.draft}<span class="dr">Borrador</span>{/if}
    {#if !m.flags.seen}<i class="ud" title="No leído"></i>{/if}
    <time datetime={m.date === null ? undefined : new Date(m.date * 1000).toISOString()} title={fullTime(m.date)}>{msgTime(m.date)}</time>
  </button>
  {#if open}
    <div class="mb">
      {#if files.length}<Attachments message={m} {files} />{/if}
      <MessageBody message={m} />
      <div class="acts" role="group" aria-label={m.flags.draft ? 'Borrador' : `Responder al mensaje de ${fromName}`}>
        {#if m.flags.draft}
          <button onclick={() => compose.edit(m)} disabled={compose.opening}><Icon name="draft" size={14} /> Seguir escribiendo</button>
        {:else}
          <button onclick={() => respond('reply')}><Icon name="reply" size={14} /> Responder</button>
          {#if m.to.length + m.cc.length > 1}<button onclick={() => respond('replyAll')}><Icon name="replyall" size={14} /> A todos</button>{/if}
          <button onclick={() => respond('forward')}><Icon name="forward" size={14} /> Reenviar</button>
          {#if many}<button class="more" onclick={menu} aria-haspopup="menu" aria-label={`Más acciones sobre el mensaje de ${fromName}`} title="Más acciones sobre este correo"><Icon name="dots" size={14} /></button>{/if}
        {/if}
      </div>
    </div>
  {/if}
</section>

<style>
  /* Plegado, un mensaje es una línea. Abierto, lo marcan un tinte que se apaga bajo la cabecera y un filete que lo
     acompaña hasta el final: se ve dónde acaba cada uno sin meter el texto en una caja dentro de otra. */
  .msg {
    position: relative;
    border-radius: 12px;
    margin: 2px -10px;
    padding: 0 10px;
  }
  :global(.msg:not(.open)) + .msg:not(.open)::before {
    content: '';
    position: absolute;
    left: 56px;
    right: 10px;
    top: -1px;
    height: 1px;
    background: var(--line2);
  }
  .msg.open {
    --tint: var(--pbg, var(--bg1));
    background: linear-gradient(to bottom, color-mix(in srgb, var(--tint) 70%, transparent), transparent 92px) no-repeat;
    border-radius: 12px 12px 0 0;
    margin: 14px -10px;
    padding: 4px 10px 2px 12px;
  }
  .msg.open::after {
    content: '';
    position: absolute;
    inset: 0;
    /* El filete nace curvado en la esquina, siguiendo la del tinte */
    border-left: 2px solid var(--pln, var(--line));
    border-top-left-radius: 12px;
    pointer-events: none;
  }
  .msg.open .mh:hover {
    background: none;
  }
  .msg.pc .who {
    color: var(--pfg);
  }
  .mh {
    display: flex;
    gap: 10px;
    align-items: center;
    width: 100%;
    text-align: left;
    padding: 10px 4px;
  }
  .mh {
    border-radius: 8px;
  }
  .mh:hover {
    background: var(--bg1);
  }
  .mm {
    flex: 1;
    min-width: 0;
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 0 6px;
    align-items: baseline;
  }
  .who {
    font-weight: 600;
    white-space: nowrap;
  }
  .mail,
  .to {
    color: var(--mut);
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .msg.open .mh {
    gap: 14px;
    padding: 12px 4px;
  }
  .msg.open .who {
    font-size: 15px;
  }
  .msg.open .mail,
  .msg.open .to {
    font-size: 13px;
  }
  .msg.open time {
    font-size: 13px;
  }
  .box .acc-dot {
    vertical-align: 0;
  }
  .msg.open .to {
    grid-column: 1 / -1;
  }
  time {
    color: var(--mut);
    font-size: 12px;
    white-space: nowrap;
  }
  .dr {
    flex: none;
    color: var(--acc-text);
    font-size: 12.5px;
  }
  .ud {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--acc);
    flex: none;
  }
  .mb {
    padding: 4px 4px 12px;
  }
  .acts {
    display: flex;
    gap: 2px;
    margin: 12px 0 0 -7px;
  }
  .acts button {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 8px;
    font-size: 12.5px;
    color: var(--mut);
  }
  .acts button:hover {
    background: var(--bg1);
    color: var(--acc-text);
  }
  :global(:root[data-density='compacta']) .mh {
    padding: 6px 4px;
  }
</style>
