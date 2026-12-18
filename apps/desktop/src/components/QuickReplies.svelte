<script lang="ts">
  // Respuestas cortas que propone la IA al pie del hilo. Elegir una abre el redactor con ese texto; nada se envía solo.
  import { ai } from '../lib/ai.svelte';
  import { api, errorText, type Thread } from '../lib/api';
  import { compose } from '../lib/compose.svelte';
  import Icon from './Icon.svelte';

  let { thread: t }: { thread: Thread } = $props();
  let replies = $state<string[] | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);

  $effect(() => {
    void t.id;
    replies = null;
    busy = false;
    error = null;
  });

  async function suggest() {
    const id = t.id;
    busy = true;
    error = null;
    try {
      const found = await (await api()).aiQuickReplies(id);
      if (t.id === id) replies = found;
    } catch (e) {
      if (t.id === id) error = errorText(e);
    } finally {
      if (t.id === id) busy = false;
    }
  }

  function use(text: string) {
    compose.respondLast('reply');
    void compose.fill(text);
  }
</script>

{#if ai.allows(t.accountId)}
  <div class="qr">
    {#if replies}
      {#each replies as r (r)}<button class="btn sm" onclick={() => use(r)}>{r}</button>{:else}<small>No se me ocurre ninguna respuesta corta para esto.</small>{/each}
    {:else}
      <button class="lnk" onclick={suggest} disabled={busy}><Icon name={busy ? 'sync' : 'spark'} size={14} spin={busy} /> {busy ? 'Pensando respuestas…' : 'Proponer respuestas'}</button>
    {/if}
    {#if error}<small class="bad" role="alert">{error}</small>{/if}
  </div>
{/if}

<style>
  .qr {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 14px;
  }
  .qr .btn {
    white-space: normal;
    text-align: left;
    max-width: 44ch;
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
  .lnk:hover:not(:disabled) {
    text-decoration: underline;
  }
  small {
    color: var(--mut);
  }
  .bad {
    color: var(--bad);
  }
</style>
