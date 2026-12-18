<script lang="ts">
  // Lo que un agente de fuera ha pedido y no se hace sin el visto bueno del usuario: enviar o tirar algo.
  // Sale encima de todo, en una esquina, hasta que se decide.
  import { agents } from '../lib/agents.svelte';
  import { app } from '../lib/app.svelte';
  import { ago } from '../lib/format';
  import Icon from './Icon.svelte';

  const first = $derived(agents.pending[0]);
  const body = $derived(typeof first?.payload.text === 'string' ? first.payload.text : '');

  async function decide(approve: boolean) {
    if (!first) return;
    const sending = first.action === 'send_draft';
    const why = await agents.resolve(first, approve);
    if (why) app.say(`No se ha podido: ${why}`, true);
    else if (approve) app.say(sending ? 'Aprobado: el mensaje sale ahora.' : 'Aprobado.');
  }
</script>

{#if first}
  <aside class="ask" aria-label="Un agente espera tu confirmación">
    <p class="who"><Icon name="plug" size={14} /> <b>{first.client}</b> pide permiso <time>{ago(first.at)}</time></p>
    <p class="what">{first.summary}</p>
    {#if body}<pre>{body}</pre>{/if}
    <div class="acts">
      <button class="btn pri" disabled={agents.busy !== null} onclick={() => decide(true)}>{first.action === 'send_draft' ? 'Enviar' : 'Aprobar'}</button>
      <button class="btn" disabled={agents.busy !== null} onclick={() => decide(false)}>Rechazar</button>
      {#if agents.pending.length > 1}<span class="more">y {agents.pending.length - 1} más</span>{/if}
    </div>
  </aside>
{/if}

<style>
  .ask {
    position: fixed;
    right: 18px;
    bottom: 44px;
    z-index: 40;
    width: min(400px, calc(100vw - 36px));
    padding: 14px 16px;
    border-radius: var(--r2);
    background: var(--bg2);
    box-shadow:
      0 0 0 1px var(--line),
      0 12px 32px rgb(0 0 0 / 0.18);
  }
  .who {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    color: var(--ink2);
  }
  .who time {
    margin-left: auto;
    color: var(--mut);
  }
  .what {
    margin: 8px 0;
    font-weight: 600;
    line-height: 1.4;
  }
  pre {
    max-height: 160px;
    overflow: auto;
    margin-bottom: 10px;
    padding: 8px 10px;
    border-radius: var(--r1);
    background: var(--bg1);
    font: 12.5px/1.45 var(--ui);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .acts {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .more {
    margin-left: auto;
    font-size: 12.5px;
    color: var(--mut);
  }
</style>
