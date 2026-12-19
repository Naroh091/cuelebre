<script lang="ts">
  // Línea temporal de un hilo largo, a la derecha de la lectura: cuántos mensajes hay, en cuál estás y un salto a
  // cualquiera. Sigue el orden en que se leen (lo más nuevo arriba, si así está elegido); los números son los del hilo.
  import type { Message } from '../lib/api';
  import { app } from '../lib/app.svelte';
  import { addrName, msgTime } from '../lib/format';

  /** `messages`, en el orden en que se leen; `chrono`, del más antiguo al más reciente. */
  let { messages, chrono }: { messages: Message[]; chrono: Message[] } = $props();

  /** Con muchos mensajes los puntos se pisan: queda la raya y el tirador. */
  const MAX_TICKS = 24;
  const n = $derived(messages.length);
  const cur = $derived(Math.max(0, messages.findIndex((m) => m.id === app.at)));
  const now = $derived(messages[cur]);
  const number = (m: Message) => chrono.findIndex((x) => x.id === m.id) + 1;
  const who = (m: Message) => (m.from[0] ? (app.isSelf(m.from[0]) ? 'Tú' : addrName(m.from[0])) : 'Remitente desconocido');
  const day = (m: Message | undefined) => (m?.date ? new Date(m.date * 1000).toLocaleDateString('es-ES', { day: 'numeric', month: 'short' }).replace('.', '') : '');
  const at = (i: number) => `calc(23px + (100% - 46px) * ${n > 1 ? i / (n - 1) : 0})`;
  /** Los que estaban sin leer al abrir el hilo. */
  const fresh = $derived(messages.filter((m) => app.fresh.has(m.id)));
  /** Por dónde empezar a leerlos: el más antiguo. */
  const firstFresh = $derived(fresh.length ? fresh.reduce((a, b) => (number(a) < number(b) ? a : b)) : null);

  let track = $state<HTMLElement | null>(null);
  let dragging = $state(false);

  function go(i: number, open = false, fast = false) {
    const m = messages[Math.min(n - 1, Math.max(0, i))];
    if (m) app.goMessage(m.id, open, fast);
  }

  /** El mensaje que cae a la altura del puntero: el tirador va de uno en uno, no por píxeles. */
  function toPointer(y: number) {
    if (!track) return;
    const r = track.getBoundingClientRect();
    const i = Math.round(((y - r.top - 23) / Math.max(1, r.height - 46)) * (n - 1));
    if (messages[Math.min(n - 1, Math.max(0, i))]?.id !== now?.id) go(i, false, true);
  }

  function down(e: PointerEvent) {
    if ((e.target as HTMLElement).closest('.tick')) return;
    track?.setPointerCapture(e.pointerId);
    dragging = true;
    toPointer(e.clientY);
  }

  function keys(e: KeyboardEvent) {
    const step: Record<string, number> = { ArrowDown: cur + 1, ArrowUp: cur - 1, PageDown: cur + 5, PageUp: cur - 5, Home: 0, End: n - 1 };
    if (e.key in step) go(step[e.key] ?? cur);
    else if (e.key === 'Enter' || e.key === ' ') go(cur, true);
    else return;
    e.preventDefault();
    e.stopPropagation();
  }
</script>

<nav class="line" class:dragging aria-label="Mensajes de la conversación">
  <button class="end" onclick={() => go(0)} title="Ir al primero de la lista">{day(messages[0])}</button>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="track" bind:this={track} onpointerdown={down} onpointermove={(e) => dragging && toPointer(e.clientY)} onpointerup={() => (dragging = false)} onpointercancel={() => (dragging = false)}>
    {#if n <= MAX_TICKS}
      {#each messages as m, i (m.id)}
        <button
          class="tick pc"
          class:fresh={app.fresh.has(m.id)}
          class:cur={i === cur}
          style:--h={app.hue(m.from[0]?.email)}
          style:top={at(i)}
          tabindex="-1"
          onclick={() => go(i, true)}
          aria-label={`Mensaje ${number(m)} de ${n}, de ${who(m)}, ${msgTime(m.date)}`}
          title={`${who(m)}, ${msgTime(m.date)}`}
        ></button>
      {/each}
    {/if}
    <div
      class="handle"
      style:top={`calc(${at(cur)} - 23px)`}
      role="slider"
      tabindex="0"
      aria-orientation="vertical"
      aria-label="Mensaje de la conversación"
      aria-valuemin={1}
      aria-valuemax={n}
      aria-valuenow={cur + 1}
      aria-valuetext={now ? `Mensaje ${number(now)} de ${n}, de ${who(now)}, ${msgTime(now.date)}` : ''}
      onkeydown={keys}
    >
      <b>{now ? number(now) : 1} / {n}</b>
      <span>{msgTime(now?.date ?? null)}</span>
    </div>
  </div>
  <button class="end" onclick={() => go(n - 1)} title="Ir al último de la lista">{day(messages[n - 1])}</button>
  {#if firstFresh}
    <button class="new" onclick={() => app.goMessage(firstFresh.id)}>{fresh.length} sin leer</button>
  {/if}
</nav>

<style>
  .line {
    flex: none;
    width: 118px;
    padding: 14px 10px 0 4px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    font-size: 12px;
    color: var(--mut);
  }
  .end {
    padding: 2px 6px;
    margin-left: -6px;
    border-radius: var(--r1);
    color: var(--ink2);
    font-weight: 600;
    white-space: nowrap;
  }
  .end:hover {
    color: var(--acc-text);
    background: var(--acc-soft);
  }
  .track {
    position: relative;
    width: 100%;
    height: clamp(150px, 34vh, 280px);
    touch-action: none;
    cursor: pointer;
  }
  .track::before {
    content: '';
    position: absolute;
    left: 1px;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--line);
  }
  .tick {
    position: absolute;
    left: -3px;
    width: 9px;
    height: 9px;
    margin-top: -4px;
    border-radius: 50%;
    background: var(--bg2);
    border: 2px solid var(--pln);
    padding: 0;
  }
  .tick:hover {
    border-color: var(--pfg);
  }
  .tick.fresh {
    background: var(--pln);
  }
  .tick.cur {
    opacity: 0;
  }
  .handle {
    position: absolute;
    left: 0;
    right: 0;
    height: 46px;
    padding-left: 12px;
    display: flex;
    flex-direction: column;
    justify-content: center;
    line-height: 1.3;
    cursor: grab;
    border-radius: 0 var(--r1) var(--r1) 0;
    transition: top 0.12s ease;
  }
  .handle::before {
    content: '';
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: 3px;
    border-radius: 2px;
    background: var(--acc);
  }
  .handle b {
    color: var(--ink);
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  .handle span {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .dragging .handle {
    cursor: grabbing;
    transition: none;
  }
  .new {
    margin-top: 6px;
    padding: 2px 9px;
    border-radius: 999px;
    background: var(--acc-soft);
    color: var(--acc-text);
    font-weight: 600;
  }
  /* En una lectura estrecha la línea quitaría sitio al correo */
  @container lectura (max-width: 760px) {
    .line {
      display: none;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .handle {
      transition: none;
    }
  }
</style>
