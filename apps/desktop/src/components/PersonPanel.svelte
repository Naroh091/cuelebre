<script lang="ts">
  // Panel derecho, plegado por defecto. En esta versión solo «Persona», con datos reales:
  // quién escribe en el hilo abierto y sus otras conversaciones (búsqueda por su dirección).
  import { app, threadKey } from '../lib/app.svelte';
  import type { Address, Thread } from '../lib/api';
  import { addrName, initials, relTime } from '../lib/format';
  import Icon from './Icon.svelte';

  /** La persona del hilo: quien firma el último mensaje que no es tuyo; si no hay mensajes aún, el primer participante ajeno. */
  const person = $derived.by((): Address | null => {
    const t = app.openThread;
    if (!t) return null;
    for (let i = app.messages.length - 1; i >= 0; i--) {
      const f = app.messages[i]?.from[0];
      if (f && !app.isSelf(f)) return f;
    }
    return t.participants.find((p) => !app.isSelf(p)) ?? null;
  });

  let others = $state<Thread[]>([]);
  let busy = $state(false);

  $effect(() => {
    const p = person;
    const t = app.openThread;
    others = [];
    if (!p || !t) return;
    let live = true;
    busy = true;
    const own = threadKey(t);
    app
      .threadsWith(t.accountId, p.email)
      .then((r) => live && (others = r.filter((x) => threadKey(x) !== own)))
      .catch(() => live && (others = []))
      .finally(() => live && (busy = false));
    return () => (live = false);
  });

  async function show(t: Thread, email: string) {
    await app.go({ kind: 'search', query: email });
    const hit = app.threads.find((x) => threadKey(x) === threadKey(t));
    if (hit) void app.open(hit);
  }
</script>

<aside class="dock veiled" aria-label="Ficha de la persona">
  <div class="dhead">
    <h2>Persona</h2>
    <button class="ib" onclick={() => (app.personOpen = false)} aria-label="Cerrar la ficha de la persona"><Icon name="x" /></button>
  </div>
  <div class="dbody scroll">
    {#if !person}
      <p class="hint">Abre una conversación para ver aquí quién te escribe y qué más habéis hablado.</p>
    {:else}
      <div class="hero">
        <span class="av lg" aria-hidden="true">{initials(person)}</span>
        <div>
          <h3>{addrName(person)}</h3>
          <small>{person.email}</small>
        </div>
      </div>
      <h4>Otras conversaciones</h4>
      {#if busy}
        <p class="hint" role="status">Buscando…</p>
      {:else if !others.length}
        <p class="hint">No hay más conversaciones con esta persona en la cuenta.</p>
      {:else}
        <ul class="plist">
          {#each others as o (threadKey(o))}
            <li>
              <button onclick={() => show(o, person.email)}><span class="g">{o.subject || '(sin asunto)'}</span><small>{relTime(o.lastDate)}</small></button>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
  </div>
</aside>

<style>
  .dock {
    width: 320px;
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    background-color: var(--bg2);
    border-radius: var(--r3);
    margin: 4px 0 6px;
    overflow: hidden;
    position: relative;
  }
  :global(:root[data-reach='muy']) .dock {
    background-color: color-mix(in srgb, var(--bg2) 90%, transparent);
  }
  .dhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 8px 4px 14px;
  }
  .dhead .ib {
    color: var(--ink);
  }
  h2 {
    font: 600 12.5px var(--ui);
    color: var(--ink2);
  }
  .dbody {
    flex: 1;
    padding: 8px 14px 14px;
  }
  .hero {
    display: flex;
    gap: 12px;
    align-items: center;
    min-width: 0;
  }
  .hero > div {
    min-width: 0;
  }
  h3 {
    font: 600 18px var(--serif);
    overflow-wrap: anywhere;
  }
  .hero small {
    color: var(--mut);
    display: block;
    overflow-wrap: anywhere;
  }
  h4 {
    font: 600 12.5px var(--ui);
    color: var(--mut);
    margin: 20px 0 6px;
  }
  .hint {
    color: var(--mut);
    line-height: 1.55;
  }
  .plist {
    list-style: none;
    margin: 0 -6px;
    padding: 0;
    display: grid;
    gap: 2px;
  }
  .plist button {
    width: 100%;
    text-align: left;
    padding: 5px 6px;
    display: flex;
    gap: 8px;
    align-items: baseline;
  }
  .plist button:hover {
    background: var(--bg1);
  }
  .g {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .plist small {
    color: var(--mut);
    white-space: nowrap;
  }
  /* En ventanas estrechas el panel flota sobre la lectura en vez de empujarla */
  @media (max-width: 1279px) {
    .dock {
      position: absolute;
      right: 8px;
      top: 0;
      bottom: 0;
      z-index: 30;
      box-shadow: var(--shadow2);
      background-color: var(--bg2);
    }
  }
</style>
