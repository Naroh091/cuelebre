<script lang="ts">
  // Vista rápida de los adjuntos de un mensaje, sobre la lectura.
  import { app } from '../lib/app.svelte';
  import { fileSize } from '../lib/format';
  import AttachmentPreview from './AttachmentPreview.svelte';
  import Icon from './Icon.svelte';

  const q = $derived(app.quick);
  const file = $derived(q?.files[q.at]);
  let box = $state<HTMLDivElement>();
  let back: HTMLElement | null = null;

  $effect(() => {
    if (!box) return;
    back = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    box.focus();
    return () => back?.isConnected && back.focus();
  });

  function go(delta: number) {
    if (q) q.at = (q.at + delta + q.files.length) % q.files.length;
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') app.quick = null;
    else if (e.key === 'ArrowRight' && q && q.files.length > 1) go(1);
    else if (e.key === 'ArrowLeft' && q && q.files.length > 1) go(-1);
    else return;
    e.preventDefault();
    e.stopPropagation();
  }
</script>

{#if q && file}
  <div class="ql" role="dialog" aria-label={`Vista rápida de ${file.filename ?? 'un adjunto'}`} tabindex="-1" bind:this={box} onkeydown={onKey}>
    <header>
      <div>
        <b title={file.filename}>{file.filename ?? 'Adjunto sin nombre'}</b>
        <span>{fileSize(file.size)}{q.files.length > 1 ? ` (${q.at + 1} de ${q.files.length})` : ''}</span>
      </div>
      <button class="btn" onclick={() => app.saveAttachments(q.message.id, [file])}>Guardar</button>
      {#if file.openable}<button class="btn" onclick={() => app.openAttachment(q.message.id, file)} title="Abrir con el programa del sistema">Abrir</button>{/if}
      <button class="ib" onclick={() => (app.quick = null)} aria-label="Cerrar la vista rápida" title="Cerrar (Esc)"><Icon name="x" /></button>
    </header>
    <div class="stage">
      {#if q.files.length > 1}<button class="ib prev" onclick={() => go(-1)} aria-label="Adjunto anterior" title="Anterior (←)"><Icon name="chev" size={22} /></button>{/if}
      <div class="view">
        {#key file.index}<AttachmentPreview messageId={q.message.id} {file} large />{/key}
      </div>
      {#if q.files.length > 1}<button class="ib next" onclick={() => go(1)} aria-label="Adjunto siguiente" title="Siguiente (→)"><Icon name="chev" size={22} /></button>{/if}
    </div>
  </div>
{/if}

<style>
  .ql {
    position: absolute;
    inset: 0;
    z-index: 3;
    display: flex;
    flex-direction: column;
    background: var(--bg1);
    outline: none;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 14px 10px 22px;
    border-bottom: 1px solid var(--line);
  }
  header div {
    flex: 1;
    min-width: 0;
  }
  b {
    display: block;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  header span {
    color: var(--mut);
    font-size: 12.5px;
  }
  .stage {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 16px 12px;
  }
  .view {
    flex: 1;
    min-width: 0;
    height: 100%;
  }
  .prev :global(svg) {
    transform: rotate(90deg);
  }
  .next :global(svg) {
    transform: rotate(-90deg);
  }
</style>
