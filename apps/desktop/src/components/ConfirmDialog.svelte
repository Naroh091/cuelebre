<script lang="ts">
  // Confirmación propia de la interfaz para acciones que no se deshacen (no se usa confirm() del navegador).
  import { ui } from '../lib/ui.svelte';

  let cancel = $state<HTMLButtonElement>();
  let box = $state<HTMLDivElement>();
  const c = $derived(ui.confirm);

  $effect(() => {
    if (c) cancel?.focus();
  });

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      ui.closeConfirm();
    } else if (e.key === 'Tab') {
      // El foco da vueltas entre los dos botones.
      const btns = [...(box?.querySelectorAll('button') ?? [])];
      const i = btns.indexOf(document.activeElement as HTMLButtonElement);
      e.preventDefault();
      btns[(i + (e.shiftKey ? btns.length - 1 : 1)) % btns.length]?.focus();
    }
  }
</script>

{#if c}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={(e) => e.target === e.currentTarget && ui.closeConfirm()}>
    <div class="dlg" role="alertdialog" aria-modal="true" aria-labelledby="cf-t" aria-describedby="cf-b" tabindex="-1" bind:this={box} onkeydown={onKey}>
      <h2 id="cf-t">{c.title}</h2>
      <p id="cf-b">{c.body}</p>
      <div class="acts">
        <button class="btn" bind:this={cancel} onclick={() => ui.closeConfirm()}>Cancelar</button>
        <button class="btn danger" onclick={() => ui.closeConfirm(true)}>{c.action}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .dlg {
    width: min(460px, 92vw);
    background: var(--bg2);
    border: 1px solid var(--line);
    border-radius: var(--r3);
    box-shadow: var(--shadow2);
    padding: 18px 20px;
  }
  h2 {
    font: 600 20px var(--serif);
    letter-spacing: 0.005em;
    margin-bottom: 8px;
    overflow-wrap: anywhere;
  }
  p {
    line-height: 1.6;
    color: var(--ink2);
  }
  .acts {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 16px;
  }
  .danger {
    background: var(--bad);
    border-color: var(--bad);
    color: var(--bg2);
    font-weight: 600;
  }
</style>
