<script lang="ts">
  // Tira de adjuntos de un mensaje, con miniatura. Al pulsar uno se abre la vista rápida.
  import { app } from '../lib/app.svelte';
  import type { Attachment, Message } from '../lib/api';
  import { fileSize } from '../lib/format';
  import AttachmentPreview from './AttachmentPreview.svelte';
  import Icon from './Icon.svelte';

  let { message: m, files }: { message: Message; files: Attachment[] } = $props();

  const total = $derived(files.reduce((n, f) => n + f.size, 0));
  let saving = $state(false);

  async function saveAll() {
    saving = true;
    await app.saveAttachments(m.id, files);
    saving = false;
  }
</script>

<section class="atts" aria-label="Adjuntos">
  <div class="head">
    <Icon name="clip" size={15} />
    <span>{files.length === 1 ? '1 adjunto' : `${files.length} adjuntos, ${fileSize(total)}`}</span>
    <button onclick={saveAll} disabled={saving}>{saving ? 'Guardando…' : files.length === 1 ? 'Guardar' : 'Guardar todos'}</button>
  </div>
  <ul class="scroll">
    {#each files as f, i (f.index)}
      <li>
        <button class="att" onclick={() => (app.quick = { message: m, files, at: i })} title={f.filename ?? 'Adjunto sin nombre'} aria-label={`Ver ${f.filename ?? 'adjunto sin nombre'}, ${fileSize(f.size)}`}>
          <span class="th"><AttachmentPreview messageId={m.id} file={f} /></span>
          <span class="fn">{f.filename ?? 'Adjunto sin nombre'}</span>
          <span class="fs">{fileSize(f.size)}</span>
        </button>
      </li>
    {/each}
  </ul>
</section>

<style>
  .atts {
    padding: 12px 0 10px;
    margin-bottom: 16px;
    border-top: 1px solid var(--line2);
    border-bottom: 1px solid var(--line2);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--ink2);
  }
  .head button {
    color: var(--acc-text);
    padding: 2px 6px;
    text-decoration: underline;
    text-decoration-color: var(--line);
    text-underline-offset: 3px;
  }
  .head button:hover:not(:disabled) {
    text-decoration-color: currentColor;
  }
  ul {
    list-style: none;
    display: flex;
    gap: 14px;
    /* Deja sitio al contorno de la miniatura, que el desplazamiento recortaría */
    margin: 8px -3px 0;
    padding: 3px 3px 6px;
  }
  .att {
    display: block;
    width: 158px;
    text-align: left;
    border-radius: 8px;
  }
  .th {
    display: block;
    height: 108px;
    border-radius: 8px;
    overflow: hidden;
    box-shadow: 0 0 0 1px var(--line);
  }
  .att:hover .th {
    box-shadow: 0 0 0 2px var(--acc);
  }
  .fn {
    display: block;
    margin-top: 6px;
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fs {
    display: block;
    color: var(--mut);
    font-size: 12px;
  }
</style>
