<script lang="ts">
  // Una View a página completa. Sigue montada, aunque no se vea, mientras el usuario anda por otras
  // partes del programa: así lo que estuviera haciendo no empieza de cero al volver.
  import { untrack } from 'svelte';
  import { grantable, views } from '../lib/views.svelte';
  import Icon from './Icon.svelte';
  import ViewFrame from './ViewFrame.svelte';

  let { id, shown }: { id: number; shown: boolean } = $props();

  const view = $derived(views.get(id));
  // Solo esto recarga el marco: una versión nueva o un cambio de permisos. Lo demás (la marca, fijarla) no.
  const revision = $derived(view?.revision);
  const granted = $derived(view?.granted.join() ?? '');
  let source = $state<string | null>(null);
  let failed = $state(false);

  $effect(() => {
    void revision;
    const v = untrack(() => views.get(id));
    if (!v) return;
    let gone = false;
    views.source(v).then(
      (s) => !gone && ((source = s), (failed = false)),
      () => !gone && (failed = true),
    );
    return () => (gone = true);
  });
</script>

{#if view}
  <div class="full" hidden={!shown}>
    <header>
      <button class="ib" onclick={() => (views.screen = { kind: 'home' })} aria-label="Volver a todas las Views" title="Todas las Views"><span class="back"><Icon name="chev" /></span></button>
      <h2>{view.manifest.name}</h2>
      <span class="grow"></span>
      {#if grantable(view.manifest).length}<button class="btn sm" onclick={() => (views.consent = view)}><Icon name="shield" size={13} /> Permisos</button>{/if}
      <button class="btn sm" onclick={() => (views.screen = { kind: 'edit', id })}><Icon name="draft" size={13} /> Editar</button>
    </header>
    {#if failed}
      <p class="none">No se ha podido cargar esta View.</p>
    {:else if source !== null}
      {#key `${revision}:${granted}`}
        <ViewFrame {id} {source} placement="page" title={view.manifest.name} onbadge={(b) => views.setBadge(id, b)} />
      {/key}
    {/if}
  </div>
{/if}

<style>
  .full {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .full[hidden] {
    display: none;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 14px 8px 8px;
    border-bottom: 1px solid var(--line2);
  }
  .back {
    display: inline-flex;
    transform: rotate(90deg);
  }
  .grow {
    flex: 1;
  }
  h2 {
    font: 600 14px var(--ui);
  }
  .none {
    padding: 22px 28px;
    color: var(--mut);
  }
</style>
