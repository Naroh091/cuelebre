<script lang="ts">
  // Cabecera de una fila con rejilla fija por tramo de ancho: marca, fecha, omnibarra y controles; el resto es la escena.
  import { ai } from '../lib/ai.svelte';
  import { app } from '../lib/app.svelte';
  import { look } from '../lib/look.svelte';
  import { KEYS } from '../lib/shortcuts';
  import { ui } from '../lib/ui.svelte';
  import CalendarLeaf from './CalendarLeaf.svelte';
  import Icon from './Icon.svelte';
  import Omnibar from './Omnibar.svelte';

  const mac = /Mac|iPhone|iPad/.test(navigator.platform);
  const hasMail = $derived(app.accounts.length > 0);
</script>

<!-- Se puede arrastrar la ventana desde cualquier hueco de la cabecera; los botones y la búsqueda quedan fuera. -->
<header class="top" data-tauri-drag-region="deep">
  <div class="brand">
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" aria-hidden="true">
      <path d="M18.5 6.5c-1.600-2.300-5-3-7.600-1.600C8 6.400 7.600 10 10.500 11.400l3.200 1.500c2.700 1.300 2.300 4.700-.4 5.900-2.700 1.200-6 .3-7.800-2" />
      <circle cx="18.6" cy="6.3" r="1.15" fill="currentColor" stroke="none" />
    </svg>
    Cuelebre
  </div>
  <CalendarLeaf />
  <div class="mid" data-tauri-drag-region={hasMail ? 'false' : undefined}>{#if hasMail}<Omnibar />{/if}</div>
  <div class="topact" role="toolbar" aria-label="Órdenes, apariencia y paneles">
    <button class="kbtn" onclick={() => (app.paletteOpen = true)} aria-label="Abrir la paleta de órdenes" title="Paleta de órdenes"><kbd>{mac ? '⌘K' : 'Ctrl K'}</kbd></button>
    <button
      class="ib"
      id="lookbtn"
      onclick={() => (look.panelOpen = !look.panelOpen)}
      aria-label="Cambiar la apariencia: colores, escena y hora"
      title="Apariencia"
      aria-haspopup="dialog"
      aria-expanded={look.panelOpen}
    >
      <Icon name="brush" />
    </button>
    <button class="ib" onclick={() => look.toggleTheme()} aria-label={look.theme === 'dark' ? 'Cambiar a tema claro' : 'Cambiar a tema oscuro'} title="Cambiar entre claro y oscuro">
      <Icon name={look.theme === 'dark' ? 'sun' : 'moon'} />
    </button>
    <button class="ib" onclick={() => (ui.prefs = 'general')} aria-label="Preferencias" title={`Preferencias (${KEYS.prefs})`} aria-haspopup="dialog"><Icon name="sliders" /></button>
    {#if hasMail}
      <button class="ib" onclick={() => (ai.askOpen = !ai.askOpen)} aria-pressed={ai.askOpen} aria-label="Mostrar u ocultar el asistente" title="Asistente: pregunta por tu correo">
        <Icon name="spark" />
      </button>
      <button class="ib" onclick={() => ((ai.askOpen = false), (app.personOpen = !app.personOpen))} aria-pressed={app.personOpen && !ai.askOpen} aria-label="Mostrar u ocultar la ficha de la persona" title="Ficha de la persona">
        <Icon name="user" />
      </button>
    {/if}
  </div>
</header>

<style>
  .top {
    position: relative;
    z-index: 2;
    display: grid;
    grid-template-columns: var(--c1) var(--c2) var(--c3) minmax(0, 1fr);
    align-items: center;
    column-gap: 12px;
    padding: 0 12px 0 10px;
    height: var(--hh);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
    font: 600 19px var(--ui);
  }
  /* Sitio para los botones de la ventana en macOS: encima de la marca, o a su izquierda si la cabecera es baja */
  :global(:root[data-lights]) .brand {
    align-self: end;
    padding: 0 0 12px 4px;
  }
  :global(:root[data-lights][data-scene='none']) .brand {
    align-self: center;
    padding: 0 0 0 72px;
    gap: 6px;
  }
  .brand svg {
    width: 28px;
    height: 28px;
    color: var(--acc);
  }
  .mid {
    min-width: 0;
  }
  .topact {
    display: flex;
    gap: 2px;
    align-items: center;
    justify-self: start;
    padding: 3px;
    border-radius: 12px;
    background: color-mix(in srgb, var(--bg2) 78%, transparent);
    -webkit-backdrop-filter: blur(10px) saturate(1.2);
    backdrop-filter: blur(10px) saturate(1.2);
  }
  :global(:root[data-scene='none']) .topact {
    background: none;
    -webkit-backdrop-filter: none;
    backdrop-filter: none;
  }
  .kbtn {
    height: 30px;
    padding: 0 7px;
    display: inline-flex;
    align-items: center;
  }
  .kbtn:hover {
    background: var(--bg3);
  }
  .kbtn kbd {
    border: 0;
    background: none;
    padding: 0;
    font-size: 12px;
    color: var(--ink2);
  }
</style>
