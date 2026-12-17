<script lang="ts">
  // Explica la primera sincronización de una cuenta recién añadida. Se puede cerrar cuando se quiera:
  // la descarga sigue en segundo plano y la barra de estado cuenta por dónde va.
  import { app } from '../lib/app.svelte';

  let accept = $state<HTMLButtonElement>();
  const acc = $derived(app.introId === null ? null : app.account(app.introId));
  const s = $derived(acc ? app.status[acc.id] : undefined);
  const p = $derived(s?.progress ?? null);
  const failed = $derived(s?.state === 'error' || s?.state === 'offline');

  $effect(() => {
    if (acc) accept?.focus();
  });

  const close = () => (app.introId = null);

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      close();
    } else if (e.key === 'Tab') {
      // Solo hay un control: el foco no sale del diálogo.
      e.preventDefault();
    }
  }
</script>

{#if acc}
  <div class="scrim">
    <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="si-t" aria-describedby="si-b" tabindex="-1" onkeydown={onKey}>
      <h2 id="si-t">Vamos a sincronizar tus correos</h2>
      <div id="si-b">
        <p>Traemos los mensajes más recientes de <b>{acc.email}</b>, hasta 500 por carpeta, empezando por la bandeja de entrada.</p>
        <p>Puede tardar unos minutos. Mientras tanto ya puedes leer lo que vaya llegando; abajo verás por dónde va.</p>
      </div>
      <div class="prog" class:bad={failed}>
        {#if failed}
          <p role="alert">{s?.message ?? 'No se ha podido sincronizar. Lo volveremos a intentar.'}</p>
        {:else if s?.state === 'idle'}
          <progress max="1" value="1" aria-label="Sincronización"></progress>
          <p>Tu correo está al día.</p>
        {:else}
          <!-- Sin valor mientras no se sabe cuánto falta: la barra se muestra indeterminada. -->
          <progress max={p?.folderCount || 1} value={p?.folder ? p.folderNumber - 1 + p.folderDone / Math.max(1, p.folderTotal) : undefined} aria-label="Sincronización"></progress>
          <p>{app.progressText(acc.id) ?? 'Conectando con Gmail…'}</p>
        {/if}
      </div>
      <div class="acts">
        <button class="btn pri" bind:this={accept} onclick={close}>Aceptar</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .dlg {
    width: min(480px, 92vw);
    background: var(--bg2);
    border: 1px solid var(--line);
    border-radius: var(--r3);
    box-shadow: var(--shadow2);
    padding: 24px 26px 20px;
  }
  h2 {
    font: 600 22px var(--serif);
    letter-spacing: 0.005em;
    margin-bottom: 10px;
  }
  p {
    line-height: 1.6;
    color: var(--ink2);
    overflow-wrap: anywhere;
  }
  #si-b p + p {
    margin-top: 8px;
  }
  b {
    color: var(--ink);
    font-weight: 600;
  }
  .prog {
    margin-top: 18px;
    min-height: 40px;
    font-variant-numeric: tabular-nums;
  }
  .prog p {
    font-size: 12.5px;
    margin-top: 6px;
  }
  .prog.bad p {
    color: var(--bad);
  }
  progress {
    display: block;
    width: 100%;
    height: 6px;
    accent-color: var(--acc);
  }
  .acts {
    display: flex;
    justify-content: flex-end;
    margin-top: 16px;
  }
</style>
