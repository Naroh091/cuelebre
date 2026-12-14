<script lang="ts">
  // Campo de direcciones: se escribe texto separado por comas o punto y coma (vale «Nombre <correo>»)
  // y se convierte en fichas al escribir el separador o al salir del campo.
  import { compose, type Editing, type FieldName } from '../lib/compose.svelte';
  import Icon from './Icon.svelte';

  let { draft: d, field, label }: { draft: Editing; field: FieldName; label: string } = $props();
  let input = $state<HTMLInputElement>();
  const id = $derived(`cmp-${field}`);
  const chips = $derived(d[field]);

  function onInput() {
    // Un separador fuera de comillas y de «<…>» cierra la ficha.
    if (/[,;\n]/.test(d.pending[field].replace(/"[^"]*"?|<[^>]*>?/g, ''))) compose.commit(field);
  }
  function onKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.metaKey && !e.ctrlKey) {
      e.preventDefault();
      compose.commit(field);
    } else if (e.key === 'Backspace' && !d.pending[field] && chips.length) {
      // Borrar con el campo vacío devuelve la última ficha al texto, para corregirla.
      const last = chips.pop();
      if (last) d.pending[field] = last.raw.includes('<') || !last.name ? last.raw : `${last.name} <${last.email}>`;
      e.preventDefault();
    }
  }
  function onPaste(e: ClipboardEvent) {
    const text = e.clipboardData?.getData('text/plain') ?? '';
    if (!/[,;\n]/.test(text)) return;
    e.preventDefault();
    d.pending[field] += text;
    compose.commit(field);
  }
  function remove(i: number) {
    chips.splice(i, 1);
    compose.error = null;
    input?.focus();
  }
</script>

<div class="field">
  <label for={id}>{label}</label>
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="box" onclick={(e) => e.target === e.currentTarget && input?.focus()}>
    {#each chips as c, i (i)}
      <span class="chip" class:bad={!c.valid} title={c.valid ? c.email : `«${c.raw}» no es una dirección válida`}>
        {#if !c.valid}<Icon name="alert" size={12} /><span class="sr">Dirección no válida: </span>{/if}
        <span class="t">{c.valid ? (c.name ?? c.email) : c.raw}</span>
        <button type="button" onclick={() => remove(i)} aria-label={`Quitar ${c.valid ? c.email : c.raw}`}><Icon name="x" size={11} /></button>
      </span>
    {/each}
    <input
      {id}
      bind:this={input}
      bind:value={d.pending[field]}
      type="text"
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      data-field={field}
      oninput={onInput}
      onkeydown={onKey}
      onpaste={onPaste}
      onblur={() => compose.commit(field)}
    />
  </div>
</div>

<style>
  .field {
    display: flex;
    align-items: baseline;
    gap: 10px;
    padding: 5px 0;
    border-bottom: 1px solid var(--line2);
    flex: 1;
    min-width: 0;
  }
  label {
    width: 52px;
    flex: none;
    color: var(--mut);
    font-size: 12.5px;
  }
  .box {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 5px;
    cursor: text;
  }
  input {
    flex: 1;
    min-width: 140px;
    border: 0;
    background: none;
    outline: 0;
    padding: 3px 0;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    padding: 1px 3px 1px 9px;
    border-radius: 999px;
    background: var(--bg3);
    color: var(--ink);
    font-size: 12.5px;
  }
  .chip .t {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chip.bad {
    background: var(--bad-bg);
    color: var(--bad);
    box-shadow: inset 0 0 0 1px var(--bad);
  }
  .chip button {
    width: 17px;
    height: 17px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    color: inherit;
    opacity: 0.7;
  }
  .chip button:hover {
    opacity: 1;
    background: color-mix(in srgb, currentColor 16%, transparent);
  }
</style>
