<script lang="ts">
  // Cuerpo de un mensaje. El HTML del correo solo se pinta dentro de un iframe aislado (ver lib/mailhtml.ts);
  // el texto plano se pinta como texto, con los enlaces detectados. Nunca se usa {@html} con contenido de correo.
  import { app } from '../lib/app.svelte';
  import type { Message } from '../lib/api';
  import { linkify } from '../lib/format';
  import { hasOwnImages, inlineMessageImages } from '../lib/images';
  import { settings } from '../lib/settings.svelte';
  import { READER_SANDBOX, estimateHeight, hasRemoteContent, mailDocument } from '../lib/mailhtml';
  import Icon from './Icon.svelte';

  let { message: m }: { message: Message } = $props();

  let width = $state(640);
  const allowed = $derived(settings.values.remoteImages || app.remoteImages.has(m.id));
  const remote = $derived(m.html !== null && hasRemoteContent(m.html));
  /** El HTML con las imágenes que trae el propio mensaje, cuando ya se han leído. */
  let full = $state<{ from: string; html: string } | null>(null);
  $effect(() => {
    const html = m.html;
    if (html === null || full?.from === html || !hasOwnImages(html, m.attachments)) return;
    let here = true;
    void inlineMessageImages(m.id, html, m.attachments).then((done) => {
      if (here) full = { from: html, html: done };
    });
    return () => {
      here = false;
    };
  });
  const shown = $derived(full?.from === m.html ? full?.html : m.html);
  const doc = $derived(m.html === null ? null : mailDocument(shown ?? m.html, allowed));
  const estimate = $derived(m.html === null ? 0 : estimateHeight(m.html, width));
  // El mensaje ocupa lo que mide y quien se desplaza es el panel de lectura, no el marco. Hasta que se
  // puede medir vale una estimación; si la medida falla, el marco aún deja llegar al final.
  let measured = $state<{ of: string; height: number } | null>(null);
  const height = $derived(measured && measured.of === doc ? measured.height : Math.max(140, estimate));

  /** Sigue la altura real del documento: al cargar, y cuando cambia (imágenes que llegan, otro ancho). */
  function fit(frame: HTMLIFrameElement) {
    let watch: ResizeObserver | null = null;
    const measure = () => {
      const body = frame.contentDocument?.body;
      const of = frame.srcdoc;
      if (!body || !of) return;
      const next = Math.ceil(Math.max(body.getBoundingClientRect().height, body.scrollHeight));
      if (next > 0 && (measured?.of !== of || Math.abs(measured.height - next) > 1)) measured = { of, height: next };
    };
    const onLoad = () => {
      watch?.disconnect();
      const body = frame.contentDocument?.body;
      if (!body) return;
      watch = new ResizeObserver(measure);
      watch.observe(body);
      measure();
    };
    frame.addEventListener('load', onLoad);
    return () => {
      frame.removeEventListener('load', onLoad);
      watch?.disconnect();
    };
  }
  const parts = $derived(m.html === null ? linkify(m.text ?? '') : []);
</script>

{#if doc !== null}
  {#if remote && !allowed}
    <div class="note warn">
      <Icon name="shield" />
      <span><b>Imágenes remotas bloqueadas</b> para que el remitente no sepa que lo has abierto.</span>
      <button class="btn sm" onclick={() => app.remoteImages.add(m.id)}>Cargar imágenes</button>
    </div>
  {/if}
  <div class="frame" bind:clientWidth={width}>
    {#key allowed}
      <iframe title={`Contenido del mensaje: ${m.subject || 'sin asunto'}`} sandbox={READER_SANDBOX} srcdoc={doc} referrerpolicy="no-referrer" style:height={`${height}px`} {@attach fit}></iframe>
    {/key}
  </div>
{:else if parts.length}
  <div class="text">
    {#each parts as p, i (i)}{#if p.href}<a href={p.href} target="_blank" rel="noopener noreferrer">{p.text}</a>{:else}{p.text}{/if}{/each}
  </div>
{:else}
  <p class="nobody">Este mensaje no tiene texto.</p>
{/if}

<style>
  .frame {
    border-radius: var(--r2);
    overflow: hidden;
    background: #fff;
    box-shadow: 0 0 0 1px var(--line2);
  }
  iframe {
    display: block;
    width: 100%;
    border: 0;
    background: #fff;
  }
  .text {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-size: 14.5px;
    line-height: 1.6;
  }
  .text a {
    color: var(--acc-text);
    text-underline-offset: 2px;
  }
  .nobody {
    color: var(--mut);
  }
  :global(:root[data-density='compacta']) .text {
    font-size: 14px;
    line-height: 1.5;
  }
</style>
