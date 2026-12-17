<script lang="ts">
  // Cuerpo de un mensaje. El HTML del correo solo se pinta dentro de un iframe aislado (ver lib/mailhtml.ts);
  // el texto plano se pinta como texto, con los enlaces detectados. Nunca se usa {@html} con contenido de correo.
  import { app } from '../lib/app.svelte';
  import type { Message } from '../lib/api';
  import { linkify } from '../lib/format';
  import { hasOwnImages, inlineMessageImages } from '../lib/images';
  import { settings } from '../lib/settings.svelte';
  import { MAIL_SANDBOX, estimateHeight, hasRemoteContent, mailDocument } from '../lib/mailhtml';
  import Icon from './Icon.svelte';

  let { message: m }: { message: Message } = $props();

  let width = $state(640);
  let tall = $state(false);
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
  const cap = $derived(Math.round(innerHeight * 0.62));
  const height = $derived(tall ? Math.max(estimate, cap) + 400 : Math.max(140, Math.min(estimate, cap)));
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
      <iframe title={`Contenido del mensaje: ${m.subject || 'sin asunto'}`} sandbox={MAIL_SANDBOX} srcdoc={doc} referrerpolicy="no-referrer" loading="lazy" style:height={`${height}px`}></iframe>
    {/key}
  </div>
  {#if estimate > cap * 0.5}
    <button class="grow" onclick={() => (tall = !tall)} aria-pressed={tall}>{tall ? 'Reducir el mensaje' : 'Ampliar el mensaje'}</button>
  {/if}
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
  .grow {
    margin-top: 6px;
    padding: 2px 8px;
    font-size: 12.5px;
    color: var(--acc-text);
  }
  .grow:hover {
    background: var(--acc-soft);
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
