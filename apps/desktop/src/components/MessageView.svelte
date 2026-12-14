<script lang="ts">
  // Un mensaje del hilo: cabecera que pliega y despliega, destinatarios, adjuntos (solo listados) y cuerpo.
  import { app } from '../lib/app.svelte';
  import { compose, type ComposeMode } from '../lib/compose.svelte';
  import type { Address, Message } from '../lib/api';
  import { addrName, fileExt, fileSize, fullTime, initials, msgTime, shortName } from '../lib/format';
  import Icon from './Icon.svelte';
  import MessageBody from './MessageBody.svelte';

  let { message: m }: { message: Message } = $props();

  const open = $derived(app.expanded.has(m.id));
  const from = $derived(m.from[0]);
  const fromName = $derived(from ? (app.isSelf(from) ? 'Tú' : addrName(from)) : 'Remitente desconocido');
  const short = (list: Address[]) => list.map((a) => (app.isSelf(a) ? 'ti' : shortName(a))).join(', ');
  const files = $derived(m.attachments.filter((a) => !a.inline));

  function respond(mode: Exclude<ComposeMode, 'new'>) {
    const t = app.openThread;
    if (t) compose.respond(mode, t, m);
  }

  function toggle() {
    if (open) app.expanded.delete(m.id);
    else app.expanded.add(m.id);
  }
</script>

<section class="msg" class:open aria-label={`Mensaje de ${fromName}, ${msgTime(m.date)}`}>
  <button class="mh" onclick={toggle} aria-expanded={open}>
    <span class="av" aria-hidden="true">{initials(from)}</span>
    <span class="mm">
      <span class="who">{fromName}</span>
      {#if open}
        {#if from && !app.isSelf(from)}<span class="mail">&lt;{from.email}&gt;</span>{/if}
        <span class="to">Para {short(m.to) || 'destinatarios ocultos'}{#if m.cc.length}, con copia a {short(m.cc)}{/if}</span>
      {:else}
        <span class="to">{m.snippet}</span>
      {/if}
    </span>
    {#if !m.flags.seen}<i class="ud" title="No leído"></i>{/if}
    <time datetime={m.date === null ? undefined : new Date(m.date * 1000).toISOString()} title={fullTime(m.date)}>{msgTime(m.date)}</time>
  </button>
  {#if open}
    <div class="mb">
      {#if files.length}
        <ul class="atts" aria-label="Adjuntos">
          {#each files as a, i (i)}
            <li class="att" title="Los adjuntos aún no se pueden abrir desde Cuelebre">
              <span class="ext">{fileExt(a.filename, a.contentType)}</span>
              <span class="an">{a.filename ?? 'Adjunto sin nombre'}<small>{fileSize(a.size)}</small></span>
            </li>
          {/each}
        </ul>
      {/if}
      <MessageBody message={m} />
      <div class="acts" role="group" aria-label={`Responder al mensaje de ${fromName}`}>
        <button onclick={() => respond('reply')}><Icon name="reply" size={14} /> Responder</button>
        {#if m.to.length + m.cc.length > 1}<button onclick={() => respond('replyAll')}><Icon name="replyall" size={14} /> A todos</button>{/if}
        <button onclick={() => respond('forward')}><Icon name="forward" size={14} /> Reenviar</button>
      </div>
    </div>
  {/if}
</section>

<style>
  .msg {
    border-top: 1px solid var(--line2);
  }
  .msg:first-of-type {
    border-top: 0;
  }
  .mh {
    display: flex;
    gap: 10px;
    align-items: center;
    width: 100%;
    text-align: left;
    padding: 10px 4px;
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
  .msg.open .to {
    grid-column: 1 / -1;
  }
  time {
    color: var(--mut);
    font-size: 12px;
    white-space: nowrap;
  }
  .ud {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--acc);
    flex: none;
  }
  .mb {
    padding: 2px 4px 16px 46px;
  }
  .atts {
    list-style: none;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin: 4px 0 10px;
  }
  .att {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border-radius: var(--r2);
    background: var(--bg1);
    font-size: 12.5px;
  }
  .ext {
    font: 700 10.500px var(--ui);
    padding: 3px 5px;
    border-radius: 4px;
    background: var(--bg3);
    color: var(--ink2);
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
  .an small {
    display: block;
    color: var(--mut);
  }
  :global(:root[data-density='compacta']) .mh {
    padding: 6px 4px;
  }
</style>
