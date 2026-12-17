<script lang="ts">
  // Redactor de texto plano con adjuntos. Las respuestas se escriben al pie del hilo; un mensaje nuevo ocupa el panel de lectura.
  // El texto citado va siempre en el <textarea>: nunca se interpreta como HTML.
  import { app } from '../lib/app.svelte';
  import { compose, type Editing } from '../lib/compose.svelte';
  import { accountColor, fileSize } from '../lib/format';
  import AddressField from './AddressField.svelte';
  import Icon from './Icon.svelte';

  let { draft: d, inline, first = false }: { draft: Editing; inline: boolean; first?: boolean } = $props();
  let root = $state<HTMLElement>();
  let body = $state<HTMLTextAreaElement>();
  let picker = $state<HTMLInputElement>();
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
    // El cursor del cuerpo queda arriba, antes de la cita o del mensaje reenviado.
    body?.setSelectionRange(0, 0);
    if (d.mode === 'new' || d.mode === 'forward') root.querySelector<HTMLInputElement>('[data-field="to"]')?.focus();
    else if (body) {
      body.focus({ preventScroll: true });
      body.scrollTop = 0;
    }
  });

  // Cada cambio se guarda solo, tras una pausa.
  $effect(() => {
    void compose.signature;
    compose.touch();
  });

  const total = $derived(d.files.reduce((n, f) => n + f.size, 0));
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
    compose.attach(files);
  }

  // Al pie del hilo, el cuerpo crece con lo escrito en vez de tener su propia barra de desplazamiento.
  $effect(() => {
    void d.text;
    if (!inline || !body) return;
    body.style.height = 'auto';
    body.style.height = `${Math.min(Math.max(body.scrollHeight + 2, 150), 520)}px`;
  });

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
<section class="composer" class:inline class:first aria-label={heading} bind:this={root} onkeydown={onKey} onpaste={onPaste}>
  <h2>{heading}</h2>
  {#if d.formatted}
    <p class="fmt">Este borrador tiene formato hecho en otro programa. Si lo cambias aquí, se guardará como texto sin formato.</p>
  {/if}

  {#if app.accounts.length > 1}
    <div class="line">
      <label for="cmp-from">De</label>
      {#if d.mode === 'new'}
        <i class="acc-dot" style:--dot={accountColor(app.accountIndex(d.accountId))}></i>
        <select id="cmp-from" bind:value={d.accountId}>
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

  <textarea bind:this={body} bind:value={d.text} readonly={compose.sending} aria-label="Texto del mensaje" placeholder="Escribe tu mensaje…" spellcheck="true"></textarea>

  {#if d.files.length || d.attaching.length}
    <ul class="files" aria-label={`Adjuntos, ${fileSize(total)} en total`}>
      {#each d.files as f (f.id)}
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

  {#if compose.error}
    <p class="err" role="alert"><Icon name="alert" /><span>{compose.error}</span></p>
  {/if}

  <div class="foot">
    <button class="btn pri" onclick={() => compose.send()} disabled={compose.sending}>
      {#if compose.sending}<Icon name="sync" spin /> Enviando…{:else}<Icon name="send" /> Enviar{/if}
    </button>
    <button class="btn ghost" onclick={() => picker?.click()} disabled={compose.sending}><Icon name="clip" /> Adjuntar</button>
    <input bind:this={picker} type="file" multiple hidden onchange={onPick} />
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
    font: 600 19px/1.2 var(--serif);
    letter-spacing: 0.005em;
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
  textarea {
    flex: 1;
    min-height: 150px;
    margin-top: 12px;
    padding: 0;
    border: 0;
    background: none;
    outline: 0;
    resize: none;
    font-size: 14.5px;
    line-height: 1.6;
    scrollbar-width: thin;
  }
  .inline textarea {
    flex: none;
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
  :global(:root[data-density='compacta']) textarea {
    font-size: 14px;
    line-height: 1.5;
  }
</style>
