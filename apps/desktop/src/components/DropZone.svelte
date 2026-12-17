<script lang="ts">
  // Recibe los ficheros que se sueltan sobre la lectura mientras se escribe. La capa tapa también el marco de los
  // correos, que si no se quedaría con ellos.
  import { compose } from '../lib/compose.svelte';
  import Icon from './Icon.svelte';

  let over = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  const carriesFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');

  function onDrag(e: DragEvent) {
    if (!carriesFiles(e) || compose.sending) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    over = true;
    // Al salir de la ventana no siempre llega un aviso fiable: si dejan de llegar movimientos, se retira.
    clearTimeout(timer);
    timer = setTimeout(() => (over = false), 700);
  }

  function onDrop(e: DragEvent) {
    if (!carriesFiles(e)) return;
    e.preventDefault();
    clearTimeout(timer);
    over = false;
    const files: File[] = [];
    let folders = 0;
    for (const item of e.dataTransfer?.items ?? []) {
      if (item.kind !== 'file') continue;
      const file = item.getAsFile();
      if (item.webkitGetAsEntry()?.isDirectory) folders++;
      else if (file) files.push(file);
    }
    compose.attach(files);
    if (folders) compose.error = 'Las carpetas no se pueden adjuntar. Comprímela antes en un ZIP.';
  }

  $effect(() => () => clearTimeout(timer));
</script>

<svelte:window ondragenter={onDrag} ondragover={onDrag} />

{#if over}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="drop" ondrop={onDrop}>
    <p><Icon name="clip" size={20} /> Suelta aquí para adjuntar</p>
  </div>
{/if}

<style>
  .drop {
    position: absolute;
    inset: 8px;
    z-index: 20;
    display: grid;
    place-items: center;
    border-radius: var(--r2);
    background: color-mix(in srgb, var(--acc-soft) 88%, transparent);
    box-shadow: inset 0 0 0 2px var(--acc);
    color: var(--acc-text);
  }
  p {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 15px;
    font-weight: 600;
    pointer-events: none;
  }
</style>
