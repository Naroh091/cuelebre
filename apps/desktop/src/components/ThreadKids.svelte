<script lang="ts">
  // Los correos de la conversación abierta, colgados de su fila en la bandeja. Cada uno es algo por sí mismo: se puede
  // ir a él, responderlo, reenviarlo, archivarlo o eliminarlo sin tocar el resto del hilo.
  import type { Message, Thread } from '../lib/api';
  import { app } from '../lib/app.svelte';
  import { compose } from '../lib/compose.svelte';
  import { addrName, initials, relTime } from '../lib/format';
  import { look } from '../lib/look.svelte';
  import { messageItems } from '../lib/msgmenu';
  import { ui } from '../lib/ui.svelte';
  import Icon from './Icon.svelte';

  let { thread: t }: { thread: Thread } = $props();

  /** En el mismo orden que en la lectura. */
  const list = $derived.by(() => {
    const real = app.messages.filter((m) => !m.flags.draft);
    return look.look.order === 'recent' ? real.reverse() : real;
  });
  const cur = $derived(app.at ?? list[0]?.id);
  const first = (name: string) => name.trim().split(/\s+/)[0] ?? name;
  const who = (m: Message) => (m.from[0] ? (app.isSelf(m.from[0]) ? 'Tú' : first(addrName(m.from[0]))) : 'Alguien');

  function menu(e: MouseEvent, m: Message) {
    e.preventDefault();
    e.stopPropagation();
    const row = (e.currentTarget as HTMLElement).closest<HTMLElement>('.kid') ?? (e.currentTarget as HTMLElement);
    const box = row.getBoundingClientRect();
    // Con el teclado, o desde el botón de la fila, no hay puntero: sale pegado al correo.
    const [x, y] = e.type === 'contextmenu' && (e.clientX || e.clientY) ? [e.clientX, e.clientY] : [box.right - 230, box.bottom - 4];
    ui.openMenuAt(x, y, row, messageItems(t, m));
  }

  function key(e: KeyboardEvent, m: Message) {
    if (e.target !== e.currentTarget || (e.key !== 'Enter' && e.key !== ' ')) return;
    e.preventDefault();
    e.stopPropagation();
    app.goMessage(m.id);
  }

  /** Un botón de la fila: hace lo suyo sin que el clic llegue a la fila. */
  const only = (run: () => void) => (e: MouseEvent) => {
    e.stopPropagation();
    run();
  };
</script>

<div class="kids" role="group" aria-label="Correos de la conversación">
  {#each list as m (m.id)}
    <div
      class="kid pc"
      class:fresh={app.fresh.has(m.id)}
      style:--h={app.hue(m.from[0]?.email)}
      role="option"
      aria-selected={m.id === cur}
      aria-label={`Correo de ${who(m)}, ${relTime(m.date)}${app.fresh.has(m.id) ? ', sin leer' : ''}`}
      tabindex="0"
      onclick={() => app.goMessage(m.id)}
      onkeydown={(e) => key(e, m)}
      oncontextmenu={(e) => menu(e, m)}
    >
      <div class="in">
        <span class="av" aria-hidden="true">{initials(m.from[0])}</span>
        <span class="x"><b>{who(m)}</b>{m.snippet}</span>
        <time>{relTime(m.date)}</time>
        <span class="ra">
          <button class="ib" tabindex="-1" onclick={only(() => compose.respond('reply', t, m))} aria-label="Responder a este correo" title="Responder a este correo"><Icon name="reply" size={14} /></button>
          <button class="ib" tabindex="-1" onclick={only(() => compose.respond('forward', t, m))} aria-label="Reenviar este correo" title="Reenviar este correo"><Icon name="forward" size={14} /></button>
          <button class="ib" tabindex="-1" onclick={(e) => menu(e, m)} aria-haspopup="menu" aria-label="Más acciones sobre este correo" title="Más acciones"><Icon name="dots" size={14} /></button>
        </span>
      </div>
    </div>
  {/each}
</div>

<style>
  /* Sigue a la fila abierta, con su mismo fondo: son la misma cosa, la conversación y lo que lleva dentro */
  .kids {
    --br: color-mix(in srgb, var(--acc) 30%, var(--acc-soft));
    background: var(--acc-soft);
    border-radius: 0 0 8px 8px;
    padding: 0 6px 8px 0;
    margin-bottom: 2px;
  }
  /* Cada correo cuelga de un tronco que baja del avatar de la conversación */
  .kid {
    display: grid;
    grid-template-columns: 46px minmax(0, 1fr);
    position: relative;
    font-size: 12.5px;
    cursor: default;
    outline: 0;
    padding: 1.5px 0;
  }
  .kid::before {
    content: '';
    position: absolute;
    left: 21px;
    top: 0;
    bottom: 0;
    width: 2px;
    background: var(--br);
  }
  .kid:first-child::before {
    top: -14px;
  }
  .kid:last-child::before {
    display: none;
  }
  .kid::after {
    content: '';
    position: absolute;
    left: 21px;
    top: 0;
    width: 19px;
    height: 50%;
    border: solid var(--br);
    border-width: 0 0 2px 2px;
    border-bottom-left-radius: 11px;
    box-sizing: border-box;
  }
  .kid:first-child::after {
    top: -14px;
    height: calc(50% + 14px);
  }
  .in {
    grid-column: 2;
    display: grid;
    grid-template-columns: 22px minmax(0, 1fr) auto;
    gap: 0 9px;
    align-items: center;
    min-height: 34px;
    padding: 3px 4px 3px 6px;
    border-radius: 8px;
    min-width: 0;
  }
  .av {
    width: 22px;
    height: 22px;
    font-size: 9.5px;
  }
  .x {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink2);
  }
  .x b {
    font-weight: 600;
    color: var(--pfg);
    margin-right: 6px;
  }
  time {
    color: var(--mut);
    font-size: 11.5px;
    white-space: nowrap;
    padding-right: 4px;
  }
  .ra {
    display: none;
  }
  .ra .ib {
    width: 26px;
    height: 26px;
  }
  .kid:hover .ra,
  .kid:focus-within .ra {
    display: flex;
  }
  .kid:hover time,
  .kid:focus-within time {
    display: none;
  }
  .kid:hover .in {
    background: color-mix(in srgb, var(--bg2) 55%, transparent);
  }
  .kid:focus-visible .in {
    outline: 2px solid var(--acc);
    outline-offset: -2px;
  }
  .kid[aria-selected='true'] .in {
    background: var(--bg2);
    box-shadow: 0 1px 2px rgb(0 0 0 / 0.08);
  }
  .kid[aria-selected='true'] .x,
  .kid.fresh .x {
    color: var(--ink);
  }
  /* Sin leer: un punto sobre la rama */
  .kid.fresh .in::before {
    content: '';
    position: absolute;
    left: 38px;
    top: 50%;
    width: 7px;
    height: 7px;
    margin-top: -3.5px;
    border-radius: 50%;
    background: var(--acc);
    box-shadow: 0 0 0 2px var(--acc-soft);
    z-index: 1;
  }
</style>
