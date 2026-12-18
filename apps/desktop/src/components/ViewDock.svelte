<script lang="ts">
  // Las Views de panel, junto a la conversación abierta.
  import { app } from '../lib/app.svelte';
  import { views } from '../lib/views.svelte';
  import Icon from './Icon.svelte';
  import ViewFrame from './ViewFrame.svelte';
</script>

<aside class="dock veiled" aria-label="Views de la conversación">
  <div class="dhead">
    <h2>Views</h2>
    <button class="ib" onclick={() => views.toggleDock(false)} aria-label="Cerrar el panel de Views" title="Cerrar"><Icon name="x" /></button>
  </div>
  <div class="dbody scroll">
    {#each views.panels as v (v.id)}
      <section>
        <h3>{v.manifest.name}</h3>
        {#await views.source(v) then source}
          <ViewFrame id={v.id} {source} placement="panel" thread={app.openThread?.id ?? null} title={v.manifest.name} />
        {:catch}
          <p class="hint">No se ha podido cargar.</p>
        {/await}
      </section>
    {/each}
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
  h2 {
    font: 600 13px var(--ui);
    color: var(--ink2);
  }
  .dbody {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  section {
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--line2);
  }
  h3 {
    padding: 10px 14px 0;
    font: 600 12.5px var(--ui);
    color: var(--mut);
  }
  .hint {
    padding: 12px 14px;
    color: var(--mut);
  }
</style>
