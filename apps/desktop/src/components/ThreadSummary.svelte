<script lang="ts">
  // Resumen de la conversación abierta. Solo se pide cuando el usuario lo pide; el que ya hay se enseña sin gastar.
  import { ai } from '../lib/ai.svelte';
  import { api, errorText, type AiSummary, type Thread } from '../lib/api';
  import { relTime } from '../lib/format';
  import Icon from './Icon.svelte';

  let { thread: t }: { thread: Thread } = $props();
  let summary = $state<AiSummary | null>(null);
  /** Lo que va llegando mientras se escribe. */
  let live = $state('');
  let busy = $state(false);
  let error = $state<string | null>(null);
  let stop: (() => void) | null = null;
  const can = $derived(ai.allows(t.accountId));

  $effect(() => {
    const id = t.id;
    summary = null;
    live = '';
    error = null;
    busy = false;
    if (!can) return;
    let on = true;
    void api()
      .then((b) => b.aiSummary(id))
      .then((s) => on && (summary = s))
      .catch(() => {});
    return () => {
      on = false;
      stop?.();
      stop = null;
    };
  });

  async function summarize(refresh: boolean) {
    const id = t.id;
    busy = true;
    error = null;
    live = '';
    const r = ai.run(
      (b, token) => b.aiSummarize(id, token, refresh),
      (e) => {
        if (e.text && t.id === id) live += e.text;
      },
    );
    stop = r.stop;
    try {
      const s = await r.done;
      if (t.id === id) summary = s;
    } catch (e) {
      if (t.id === id) error = errorText(e);
    } finally {
      if (t.id === id) {
        busy = false;
        live = '';
        stop = null;
      }
    }
  }
</script>

{#if can}
  {#if busy || summary}
    <section class="sum" aria-label="Resumen de la conversación" aria-busy={busy}>
      <h2><Icon name="spark" size={14} /> Resumen</h2>
      <p class="txt">{busy ? live || 'Leyendo la conversación…' : summary?.text}</p>
      <div class="by">
        {#if busy}
          <button class="lnk" onclick={() => stop?.()}>Parar</button>
        {:else if summary}
          <small>Escrito por {summary.model}, {relTime(summary.createdAt)}.{#if !summary.current}{' '}La conversación ha cambiado desde entonces.{/if}</small>
          <button class="lnk" onclick={() => summarize(true)}>Volver a resumir</button>
        {/if}
      </div>
    </section>
  {:else}
    <button class="lnk start" onclick={() => summarize(false)}><Icon name="spark" size={14} /> Resumir la conversación</button>
  {/if}
  {#if error}<p class="note warn" role="alert"><Icon name="alert" /><span>{error}</span></p>{/if}
{/if}

<style>
  .sum {
    margin: 2px 0 14px;
    padding: 2px 0 2px 14px;
    border-left: 2px solid var(--acc);
    max-width: 74ch;
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 6px;
    font: 600 12.5px var(--ui);
    color: var(--acc-text);
    margin-bottom: 4px;
  }
  .txt {
    white-space: pre-wrap;
    line-height: 1.55;
    overflow-wrap: anywhere;
  }
  .by {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 12px;
    margin-top: 6px;
  }
  small {
    color: var(--mut);
    font-size: 12px;
  }
  .lnk {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--acc-text);
    font-size: 12.5px;
    font-weight: 500;
    padding: 2px 4px;
    margin-left: -4px;
  }
  .lnk:hover {
    text-decoration: underline;
  }
  .start {
    margin-bottom: 8px;
  }
</style>
