<script lang="ts">
  // Dibujo de un adjunto: la imagen, las páginas del PDF o, si no hay vista previa, su tipo.
  import type { Attachment } from '../lib/api';
  import { errorText } from '../lib/api';
  import { AUTO_LIMIT, drawPdf, imageUrl, kindOf } from '../lib/attachments';
  import { fileExt } from '../lib/format';
  import Icon from './Icon.svelte';

  let { messageId, file, large = false }: { messageId: number; file: Attachment; large?: boolean } = $props();

  const kind = $derived(kindOf(file));
  let url = $state<string | null>(null);
  let box = $state<HTMLDivElement>();
  let phase = $state<'loading' | 'ready' | 'none'>('loading');
  let error = $state<string | null>(null);

  $effect(() => {
    const [id, f, k, target] = [messageId, file, kind, box];
    let alive = true;
    let mine: string | null = null;
    phase = 'loading';
    error = null;
    url = null;
    if (k === 'other' || (!large && f.size > AUTO_LIMIT)) {
      phase = 'none';
      return;
    }
    const work = async () => {
      if (k === 'image') {
        mine = await imageUrl(id, f);
        if (alive) url = mine;
        else URL.revokeObjectURL(mine);
      } else if (target) {
        target.replaceChildren();
        await drawPdf(id, f, target, large ? Math.min(900, target.clientWidth) : 170, large ? Infinity : 1, () => alive);
      }
      if (alive) phase = 'ready';
    };
    work().catch((e) => {
      if (!alive) return;
      phase = 'none';
      error = errorText(e);
    });
    return () => {
      alive = false;
      if (mine) URL.revokeObjectURL(mine);
    };
  });
</script>

<div class="pv" class:large class:flat={phase === 'none'} aria-busy={phase === 'loading'}>
  {#if kind === 'image' && url && phase !== 'none'}
    <img src={url} alt={large ? (file.filename ?? 'Imagen adjunta') : ''} onerror={() => (phase = 'none')} />
  {/if}
  {#if kind === 'pdf'}<div class="pages" bind:this={box} hidden={phase === 'none'}></div>{/if}
  {#if phase === 'loading' && !box?.childElementCount}
    <span class="wait"><Icon name="sync" size={large ? 22 : 15} spin /></span>
  {:else if phase === 'none'}
    <span class="ext">{fileExt(file.filename, file.contentType)}</span>
    {#if large}<p>{error ? `No se ha podido mostrar: ${error}` : 'Este tipo de fichero no tiene vista previa.'}</p>{/if}
  {/if}
</div>

<style>
  .pv {
    position: relative;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background: var(--bg3);
  }
  .pv.flat {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
  }
  img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .pages[hidden] {
    display: none;
  }
  .pages :global(canvas) {
    display: block;
    width: 100%;
    height: auto;
    background: #fff;
  }
  .wait {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: var(--mut);
  }
  .ext {
    font: 700 15px var(--ui);
    letter-spacing: 0.02em;
    color: var(--ink2);
    padding: 7px 10px;
    border-radius: var(--r1);
    background: var(--bg2);
  }
  .large {
    background: none;
    overflow: auto;
  }
  .large img {
    object-fit: contain;
  }
  .large .pages {
    max-width: 900px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 4px;
  }
  .large .pages :global(canvas) {
    box-shadow: var(--shadow);
  }
  .large p {
    color: var(--ink2);
    text-align: center;
    max-width: 52ch;
  }
  .large .ext {
    font-size: 24px;
    padding: 14px 20px;
  }
</style>
