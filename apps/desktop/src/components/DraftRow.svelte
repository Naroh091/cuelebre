<script lang="ts">
  // Fila de un borrador que todavía no está en la carpeta del servidor.
  import type { SavedDraft } from '../lib/api';
  import { compose } from '../lib/compose.svelte';
  import { addrName, relTime } from '../lib/format';
  import Icon from './Icon.svelte';

  let { draft: d }: { draft: SavedDraft } = $props();
  const open = $derived(compose.draft?.draftId === d.id);
  const to = $derived(d.to.map(addrName).join(', ') || 'Sin destinatario');
</script>

<button class="draft" class:open onclick={() => compose.editLocal(d)}>
  <span class="ic"><Icon name="draft" size={16} /></span>
  <span class="body">
    <span class="r1"><span class="to">{to}</span><time>{relTime(d.updatedAt)}</time></span>
    <span class="subj">{d.subject || '(sin asunto)'}</span>
    <span class="where">{open ? 'Lo estás escribiendo' : 'Guardado en este equipo, pendiente de subir'}</span>
  </span>
</button>

<style>
  .draft {
    display: grid;
    grid-template-columns: 32px minmax(0, 1fr);
    gap: 0 10px;
    width: 100%;
    padding: 11px 8px 11px 6px;
    border-radius: 8px;
    text-align: left;
    outline-offset: -2px;
  }
  .draft:hover {
    background: var(--bg3);
  }
  .draft.open {
    background: var(--acc-soft);
  }
  .ic {
    width: 32px;
    height: 32px;
    margin-top: 3px;
    display: grid;
    place-items: center;
    color: var(--mut);
  }
  .body {
    min-width: 0;
    display: grid;
  }
  .r1 {
    display: flex;
    align-items: baseline;
    gap: 6px;
  }
  .to,
  .subj {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink2);
  }
  time,
  .where {
    font-size: 12px;
    color: var(--mut);
  }
</style>
