<script lang="ts">
  // Redactor. Las respuestas se escriben al pie del hilo; un mensaje nuevo ocupa el panel de lectura.
  import { app } from '../lib/app.svelte';
  import { compose, type Editing } from '../lib/compose.svelte';
  import { accountColor, fileSize } from '../lib/format';
  import { ai } from '../lib/ai.svelte';
  import AddressField from './AddressField.svelte';
  import Assist from './Assist.svelte';
  import { RASTER } from '../lib/images';
  import Icon from './Icon.svelte';
  import RichText from './RichText.svelte';

  let { draft: d, inline, first = false }: { draft: Editing; inline: boolean; first?: boolean } = $props();
  let root = $state<HTMLElement>();
  let body = $state<RichText>();
  let picker = $state<HTMLInputElement>();
  let assist = $state(false);
  const mac = /Mac|iPhone|iPad/.test(navigator.platform);

  const heading = $derived(
    d.mode === 'new' ? 'Mensaje nuevo' : d.mode === 'forward' ? 'Reenviar' : d.mode === 'replyAll' ? 'Responder a todos' : d.about ? `Responder a ${d.about}` : 'Responder',
  );

  // Al abrirse: a la vista, y el foco donde toca escribir primero.
  $effect(() => {
    void d.id;
    if (!root) return;
    // Se repite al acabar el turno: el cuerpo ajusta su altura justo después y podría quedar cortado por abajo.
    if (inline) {
      root.scrollIntoView({ block: 'nearest' });
      queueMicrotask(() => root?.scrollIntoView({ block: 'nearest' }));
    }
    if (d.mode === 'new' || d.mode === 'forward') root.querySelector<HTMLInputElement>('[data-field="to"]')?.focus();
    else body?.focus();
  });

  $effect(() => {
    const mine = body ?? null;
    compose.editor = mine;
    return () => {
      if (compose.editor === mine) compose.editor = null;
    };
  });

  // Cada cambio se guarda solo, tras una pausa.
  $effect(() => {
    void compose.signature;
    compose.touch();
  });

  /** Las imágenes del texto se ven en él: no salen en la lista. */
  const files = $derived(d.files.filter((f) => f.contentId === null));
  const total = $derived(files.reduce((n, f) => n + f.size, 0));
  const status = $derived(d.attaching.length ? 'Adjuntando…' : d.saving ? 'Guardando…' : d.saved !== null && d.saved === compose.signature ? 'Guardado en Borradores' : '');

  function onPick() {
    compose.attach([...(picker?.files ?? [])]);
    // Para que elegir otra vez el mismo fichero vuelva a avisar.
    if (picker) picker.value = '';
  }
  function onPaste(e: ClipboardEvent) {
    const files = [...(e.clipboardData?.files ?? [])];
    // Al copiar de un procesador de textos viene también una imagen de lo copiado: interesa el texto.
    if (!files.length || e.clipboardData?.types.includes('text/plain')) return;
    e.preventDefault();
    e.stopPropagation();
    // En el texto, una imagen pegada se queda donde está el cursor.
    if ((e.target as Element).closest('.tiptap') && files.every((f) => RASTER.includes(f.type))) void compose.insertImages(files);
    else compose.attach(files);
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      void compose.close();
    } else if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      void compose.send();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section class="composer" class:inline class:first aria-label={heading} bind:this={root} onkeydown={onKey} onpastecapture={onPaste}>
  <h2>{heading}</h2>
  {#if d.foreign}
    <p class="fmt">Este borrador se escribió en otro programa. Si lo cambias aquí, puede perder parte de su formato.</p>
  {/if}

  {#if app.accounts.length > 1}
    <div class="line">
      <label for="cmp-from">De</label>
      {#if d.mode === 'new'}
        <i class="acc-dot" style:--dot={accountColor(app.accountIndex(d.accountId))}></i>
        <select id="cmp-from" value={d.accountId} onchange={(e) => compose.changeAccount(e.currentTarget.value)}>
          {#each app.accounts as a (a.id)}<option value={a.id}>{a.email}</option>{/each}
        </select>
      {:else}
        <!-- Una respuesta sale siempre de la cuenta que recibió el mensaje -->
        <span id="cmp-from" class="fixed"><i class="acc-dot" style:--dot={accountColor(app.accountIndex(d.accountId))}></i>{app.account(d.accountId)?.email}</span>
      {/if}
    </div>
  {/if}

  <div class="torow">
    <AddressField draft={d} field="to" label="Para" />
    {#if !d.showCc}<button class="cclink" onclick={() => (d.showCc = true)} aria-label="Añadir copia y copia oculta">Cc Cco</button>{/if}
  </div>
  {#if d.showCc}
    <AddressField draft={d} field="cc" label="Cc" />
    <AddressField draft={d} field="bcc" label="Cco" />
  {/if}

  <div class="line">
    <label for="cmp-subject">Asunto</label>
    <input id="cmp-subject" type="text" bind:value={d.subject} autocomplete="off" />
  </div>

  <div class="body">
    {#key d.id}
      <RichText
        bind:this={body}
        html={d.html}
        originals={d.originals}
        images={compose.imagesOf(d)}
        editable={!compose.sending}
        label="Texto del mensaje"
        placeholder="Escribe tu mensaje…"
        onchange={(b) => compose.write(d, b)}
        onimages={(f) => void compose.insertImages(f)}
      />
    {/key}
  </div>

  {#if files.length || d.attaching.length}
    <ul class="files" aria-label={`Adjuntos, ${fileSize(total)} en total`}>
      {#each files as f (f.id)}
        <li>
          <Icon name="clip" size={13} /><span class="fn" title={f.filename}>{f.filename}</span><span class="fs">{fileSize(f.size)}</span>
          <button type="button" onclick={() => compose.detach(f)} disabled={compose.sending} aria-label={`Quitar ${f.filename}`} title="Quitar"><Icon name="x" size={11} /></button>
        </li>
      {/each}
      {#each d.attaching as name, i (i)}
        <li class="busy"><Icon name="sync" size={13} spin /><span class="fn">{name}</span></li>
      {/each}
    </ul>
  {/if}

  {#if assist && ai.ready}<Assist draft={d} />{/if}

  {#if compose.error}
    <p class="err" role="alert"><Icon name="alert" /><span>{compose.error}</span></p>
  {/if}

  <div class="foot">
    <button class="btn pri" onclick={() => compose.send()} disabled={compose.sending}>
      {#if compose.sending}<Icon name="sync" spin /> Enviando…{:else}<Icon name="send" /> Enviar{/if}
    </button>
    <button class="btn ghost" onclick={() => picker?.click()} disabled={compose.sending}><Icon name="clip" /> Adjuntar</button>
    <input bind:this={picker} type="file" multiple hidden onchange={onPick} />
    {#if ai.ready}
      <button class="btn ghost" onclick={() => (assist = !assist)} aria-pressed={assist} disabled={compose.sending} title="Escribir o cambiar el texto con la IA que has configurado"><Icon name="spark" /> Ayuda</button>
    {/if}
    <button class="btn ghost" onclick={() => compose.close()} disabled={compose.sending} title="Cerrar y seguir en otro momento (Esc)">Cerrar</button>
    <button class="btn ghost" onclick={() => compose.discard()} disabled={compose.sending}>Borrar</button>
    <span class="hint"><span class="st" role="status">{status}</span><span><kbd>{mac ? '⌘' : 'Ctrl'}</kbd> <kbd>Intro</kbd> para enviar</span></span>
  </div>
</section>

<style>
  .composer {
    display: flex;
    flex-direction: column;
    min-height: 0;
    flex: 1;
    padding: 18px 22px 16px;
    max-width: 804px;
  }
  /* Al pie del hilo: sin caja, solo un filete que lo separa de los mensajes */
  .composer.inline {
    max-width: none;
    flex: none;
    padding: 18px 4px 4px;
    margin-top: 10px;
    border-top: 1px solid var(--line);
  }
  /* Arriba del hilo: sin filete propio; lo pone el primer mensaje al empezar con borde superior */
  .composer.inline.first {
    margin: 0 0 6px;
    padding: 6px 4px 14px;
    border-top: 0;
  }
  h2 {
    font: 600 19px/1.2 var(--ui);
    margin-bottom: 10px;
  }
  .inline h2 {
    font-size: 16px;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 5px 0;
    border-bottom: 1px solid var(--line2);
  }
  .line label {
    width: 52px;
    flex: none;
    color: var(--mut);
    font-size: 12.5px;
  }
  .line input,
  .line select {
    flex: 1;
    min-width: 0;
    border: 0;
    background: none;
    outline: 0;
    padding: 3px 0;
  }
  .line input {
    font-weight: 600;
  }
  .line select {
    margin-left: -4px;
  }
  .line:focus-within,
  .torow:focus-within,
  .composer > :global(.field:focus-within) {
    border-bottom-color: var(--acc);
  }
  .fixed {
    display: flex;
    align-items: center;
    gap: 7px;
    color: var(--ink2);
    padding: 3px 0;
  }
  .torow {
    display: flex;
    align-items: baseline;
    border-bottom: 1px solid var(--line2);
  }
  .torow :global(.field) {
    border-bottom: 0;
  }
  /* Los campos de copia no se estiran: solo el cuerpo ocupa el alto libre */
  .composer > :global(.field) {
    flex: none;
  }
  .cclink {
    flex: none;
    padding: 2px 6px;
    color: var(--mut);
    font-size: 12.5px;
  }
  .cclink:hover {
    color: var(--acc-text);
    background: var(--acc-soft);
  }
  .body {
    display: flex;
    flex: 1 0 auto;
    min-height: 190px;
    margin-top: 4px;
  }
  .err {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    margin-top: 10px;
    padding: 7px 10px;
    border-radius: var(--r1);
    background: var(--bad-bg);
    color: var(--bad);
    line-height: 1.5;
  }
  .err :global(svg) {
    margin-top: 2px;
  }
  .foot {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 12px;
    flex-wrap: wrap;
  }
  .ghost {
    border-color: transparent;
    background: none;
    color: var(--ink2);
  }
  .ghost:hover:not(:disabled) {
    background: var(--bg3);
    border-color: transparent;
  }
  .fmt {
    margin-bottom: 8px;
    color: var(--mut);
    font-size: 12.5px;
  }
  .files {
    list-style: none;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    flex: none;
    margin: 12px 0 0;
    padding: 0;
  }
  .files li {
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    padding: 4px 5px 4px 9px;
    border-radius: var(--r1);
    background: var(--bg3);
    font-size: 12.5px;
  }
  .files li.busy {
    padding-right: 10px;
    color: var(--mut);
  }
  .fn {
    max-width: 260px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fs {
    color: var(--mut);
  }
  .files button {
    width: 18px;
    height: 18px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    color: var(--mut);
  }
  .files button:hover:not(:disabled) {
    background: var(--bg2);
    color: var(--ink);
  }
  .hint {
    display: flex;
    gap: 14px;
    align-items: center;
    margin-left: auto;
    color: var(--mut);
    font-size: 12px;
  }
</style>
