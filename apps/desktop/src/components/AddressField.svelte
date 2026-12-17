<script lang="ts">
  // Campo de direcciones: se escribe texto separado por comas o punto y coma (vale «Nombre <correo>»)
  // y se convierte en fichas al escribir el separador o al salir del campo. Mientras, sugiere a gente conocida.
  import { api, type Address } from '../lib/api';
  import { compose, isEmail, type Editing, type FieldName } from '../lib/compose.svelte';
  import { initials } from '../lib/format';
  import Icon from './Icon.svelte';

  let { draft: d, field, label }: { draft: Editing; field: FieldName; label: string } = $props();
  let input = $state<HTMLInputElement>();
  const id = $derived(`cmp-${field}`);
  const chips = $derived(d[field]);

  let found = $state<Address[]>([]);
  let hi = $state(-1);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let token = 0;
  const open = $derived(found.length > 0);

  function closeList() {
    clearTimeout(timer);
    token++;
    found = [];
    hi = -1;
  }
  function suggest() {
    clearTimeout(timer);
    const mine = ++token;
    const text = d.pending[field].trim();
    if (!text) return closeList();
    timer = setTimeout(async () => {
      // Si no hay sugerencias se sigue escribiendo a mano: un fallo aquí no merece un aviso.
      const list = await (await api()).suggestAddresses(text, 12).catch(() => []);
      if (mine !== token) return;
      const used = new Set([...d.to, ...d.cc, ...d.bcc].map((c) => c.email.toLowerCase()));
      found = list.filter((a) => !used.has(a.email.toLowerCase())).slice(0, 6);
      // Una dirección ya completa es lo que se quiere, aunque se parezca a otra.
      hi = found.length && !isEmail(text) ? 0 : -1;
    }, 60);
  }
  function pick(a: Address) {
    compose.pick(field, a);
    closeList();
    input?.focus();
  }
  $effect(() => () => clearTimeout(timer));

  function onInput() {
    // Un separador fuera de comillas y de «<…>» cierra la ficha.
    if (/[,;\n]/.test(d.pending[field].replace(/"[^"]*"?|<[^>]*>?/g, ''))) compose.commit(field);
    suggest();
  }
  function onKey(e: KeyboardEvent) {
    const chosen = found[hi];
    if (open && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
      e.preventDefault();
      hi = (hi + (e.key === 'ArrowDown' ? 1 : -1) + found.length) % found.length;
    } else if (open && e.key === 'Escape') {
      // Cierra solo la lista, no el redactor.
      e.preventDefault();
      e.stopPropagation();
      closeList();
    } else if (chosen && (e.key === 'Enter' || (e.key === 'Tab' && !e.shiftKey)) && !e.metaKey && !e.ctrlKey) {
      e.preventDefault();
      pick(chosen);
    } else if (e.key === 'Enter' && !e.metaKey && !e.ctrlKey) {
      e.preventDefault();
      compose.commit(field);
      closeList();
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
      role="combobox"
      aria-expanded={open}
      aria-controls={`${id}-list`}
      aria-autocomplete="list"
      aria-activedescendant={hi >= 0 ? `${id}-${hi}` : undefined}
      oninput={onInput}
      onkeydown={onKey}
      onpaste={onPaste}
      onblur={() => {
        compose.commit(field);
        closeList();
      }}
    />
    {#if open}
      <ul class="sug" id={`${id}-list`} role="listbox" aria-label="Personas sugeridas">
        {#each found as a, i (a.email)}
          <!-- El teclado se atiende en el campo, que no pierde el foco al pulsar. -->
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <li id={`${id}-${i}`} role="option" aria-selected={hi === i} class:hi={hi === i} onmousedown={(e) => e.preventDefault()} onmousemove={() => (hi = i)} onclick={() => pick(a)}>
            <span class="av" aria-hidden="true">{initials(a)}</span>
            <span class="who">{a.name ?? a.email}</span>
            {#if a.name}<span class="mail">{a.email}</span>{/if}
          </li>
        {/each}
      </ul>
    {/if}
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
    position: relative;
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
  .sug {
    position: absolute;
    top: calc(100% + 6px);
    left: -8px;
    z-index: 30;
    width: min(440px, calc(100% + 8px));
    margin: 0;
    padding: 5px;
    list-style: none;
    border: 1px solid var(--line);
    border-radius: var(--r2);
    background: var(--bg2);
    box-shadow: var(--shadow2);
  }
  .sug li {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 5px 8px;
    border-radius: var(--r1);
    cursor: default;
  }
  .sug li.hi {
    background: var(--acc-soft);
  }
  .sug .av {
    flex: none;
    width: 24px;
    height: 24px;
    font-size: 10px;
  }
  .sug .who,
  .sug .mail {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sug .who {
    flex: 0 1 auto;
    font-weight: 600;
  }
  .sug .mail {
    flex: 1 1 0;
    min-width: 60px;
    color: var(--mut);
    font-size: 12.5px;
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
