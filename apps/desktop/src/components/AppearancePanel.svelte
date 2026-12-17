<script lang="ts">
  // Panel «Apariencia»: modo, color, escena, hora de la escena (con vista previa del día), permeado, grano y densidad.
  import { app } from '../lib/app.svelte';
  import { accountColor } from '../lib/format';
  import { look, type Look } from '../lib/look.svelte';
  import { MOMENTS, SCENES, THEMES, momentName, sceneHTML, sceneVars, type ThemeKey } from '../lib/scene';
  import Icon from './Icon.svelte';

  let panel = $state<HTMLDivElement>();
  const L = $derived(look.look);
  const dark = $derived(look.theme === 'dark');
  /** Las miniaturas de la hora usan la escena elegida; si no hay ninguna, el degradado. */
  const previewScene = $derived(L.scene === 'none' ? 'degradado' : L.scene);
  const themes = Object.entries(THEMES) as [ThemeKey, (typeof THEMES)[ThemeKey]][];
  const css = (v: Record<string, string>) => Object.entries(v).map(([k, x]) => `${k}:${x}`).join(';');

  function close(refocus = true) {
    look.panelOpen = false;
    if (refocus) document.getElementById('lookbtn')?.focus();
  }

  $effect(() => {
    panel?.querySelector<HTMLElement>('[aria-pressed="true"]')?.focus();
    // Se cierra al pulsar fuera (salvo en su propio botón, que ya lo alterna).
    const away = (e: PointerEvent) => {
      const el = e.target as Element;
      if (!panel?.contains(el) && !el.closest('#lookbtn')) close(false);
    };
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  });
</script>

{#snippet seg<K extends 'mode' | 'reach' | 'grain' | 'density' | 'order'>(k: K, label: string, opts: [Look[K], string][])}
  <div class="seg" role="group" aria-label={label}>
    {#each opts as [v, text] (v)}
      <button aria-pressed={L[k] === v} onclick={() => look.set(k, v)}>{text}</button>
    {/each}
  </div>
{/snippet}

<div class="look scroll" role="dialog" aria-label="Apariencia" bind:this={panel}>
  <div class="lkh">
    <h2>Apariencia</h2>
    <button class="ib" onclick={() => close()} aria-label="Cerrar el panel de apariencia"><Icon name="x" /></button>
  </div>

  <h3>Modo</h3>
  {@render seg('mode', 'Modo claro u oscuro', [['light', 'Claro'], ['dark', 'Oscuro'], ['auto', 'Como el sistema']])}
  {#if L.follow}<p class="lkn tight">Ahora manda la hora: claro de día, oscuro al anochecer y de noche.</p>{/if}

  <h3>Color</h3>
  <div class="swg" role="group" aria-label="Tema de color">
    {#each themes as [k, t] (k)}
      <button class="sw2" aria-pressed={L.color === k} onclick={() => look.set('color', k)}>
        <i style:background={(dark ? t.D : t.L)[0]}></i><i class="b" style:background={t.a2}></i><span>{t.n}</span>
      </button>
    {/each}
  </div>

  <h3>Escena de la cabecera</h3>
  <div class="thg" role="group" aria-label="Escena de la cabecera">
    {#each SCENES as [k, n] (k)}
      <button class="th" aria-pressed={L.scene === k} onclick={() => look.set('scene', k)}>
        <!-- Miniaturas: marcado estático de lib/scene.ts -->
        <span class="thv" class:nonev={k === 'none'}>{@html sceneHTML(k, 't' + k, true)}</span><span>{n}</span>
      </button>
    {/each}
  </div>

  <h3>Hora de la escena <span class="nowm">Ahora se ve: {momentName(look.moment).toLowerCase()}</span></h3>
  <button class="autob" aria-pressed={L.time === 'auto'} onclick={() => look.set('time', 'auto')}><Icon name="clock" /> Automática, según tu hora</button>
  <div class="thg t6" role="group" aria-label="Fijar un momento del día">
    {#each MOMENTS as m (m.k)}
      <button class="th" class:now={m.k === look.moment} aria-pressed={L.time === m.k} aria-label={`Fijar ${m.n.toLowerCase()}`} title={m.n} onclick={() => look.set('time', m.k)}>
        <span class="thv" style={css(sceneVars(m.k, previewScene, look.palette))}>{@html sceneHTML(previewScene, 'h' + m.k, true)}</span><span>{m.s ?? m.n}</span>
      </button>
    {/each}
  </div>
  <div class="perm">
    <span id="follow-l">Seguir la hora también en claro y oscuro</span>
    <button class="sw" role="switch" aria-checked={L.follow} aria-labelledby="follow-l" onclick={() => look.set('follow', !L.follow)}><i></i></button>
  </div>
  <button class="btn sm" onclick={() => look.playDay()} disabled={look.preview !== null}>{look.preview ? 'Pasando el día…' : 'Ver pasar el día'}</button>

  <h3>Cuánto permea la escena</h3>
  {@render seg('reach', 'Cuánto permea la escena', [['contenida', 'Contenida'], ['amplia', 'Amplia'], ['muy', 'Muy amplia']])}
  <h3>Grano</h3>
  {@render seg('grain', 'Intensidad del grano', [['nada', 'Nada'], ['sutil', 'Sutil'], ['marcado', 'Marcado']])}
  <h3>Densidad</h3>
  {@render seg('density', 'Densidad', [['comoda', 'Cómoda'], ['compacta', 'Compacta']])}
  <h3>Orden de la conversación</h3>
  {@render seg('order', 'Orden de la conversación', [['recent', 'Más reciente primero'], ['oldest', 'Más antiguo primero']])}

  {#if app.accounts.length}
    <p class="lkn">
      {#each app.accounts as a, i (a.id)}<span class="acct"><i class="acc-dot" style:--dot={accountColor(i)}></i> {a.email}</span>{/each}
      <br />Cada cuenta toma su color del tema que elijas.
    </p>
  {/if}
  <div class="acts">
    <button class="btn sm" onclick={() => look.reset()}>Restablecer</button><span>Tu elección se guarda en este equipo.</span>
  </div>
</div>

<style>
  .look {
    position: fixed;
    top: calc(var(--hh) + 4px);
    right: 10px;
    width: 356px;
    max-height: calc(100vh - var(--hh) - 40px);
    background: var(--bg2);
    border: 1px solid var(--line);
    border-radius: var(--r3);
    box-shadow: var(--shadow2);
    z-index: 66;
    padding: 12px 14px 14px;
  }
  .lkh {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  h2 {
    font: 600 18px var(--serif);
    letter-spacing: 0.005em;
  }
  h3 {
    font: 600 12.5px var(--ui);
    color: var(--mut);
    margin: 11px 0 6px;
  }
  .nowm {
    font-weight: 400;
    float: right;
  }
  .swg,
  .thg {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 5px;
  }
  .sw2,
  .th {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
    padding: 6px 3px 4px;
    border-radius: var(--r2);
    border: 1px solid transparent;
    font-size: 11.5px;
    color: var(--ink2);
    position: relative;
  }
  .sw2 i {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    display: block;
  }
  .sw2 i.b {
    position: absolute;
    width: 13px;
    height: 13px;
    top: 20px;
    left: calc(50% + 4px);
    border: 2px solid var(--bg2);
  }
  .sw2:hover,
  .th:hover {
    background: var(--bg1);
  }
  .sw2[aria-pressed='true'],
  .th[aria-pressed='true'] {
    border-color: var(--acc);
    background: var(--acc-soft);
    color: var(--acc-text);
    font-weight: 600;
  }
  .th {
    padding: 4px 4px 3px;
  }
  .thv {
    position: relative;
    display: block;
    width: 100%;
    height: 40px;
    border-radius: 6px;
    overflow: hidden;
    border: 1px solid var(--line);
    background: var(--bg1);
  }
  .nonev {
    background: linear-gradient(to top right, transparent calc(50% - 0.7px), var(--line) calc(50% - 0.7px), var(--line) calc(50% + 0.7px), transparent calc(50% + 0.7px));
  }
  .autob {
    display: flex;
    align-items: center;
    gap: 7px;
    width: 100%;
    padding: 5px 9px;
    border: 1px solid var(--line);
    border-radius: var(--r2);
    margin-bottom: 5px;
    color: var(--ink2);
  }
  .autob:hover {
    background: var(--bg1);
  }
  .autob[aria-pressed='true'] {
    border-color: var(--acc);
    background: var(--acc-soft);
    color: var(--acc-text);
    font-weight: 600;
  }
  .t6 {
    grid-template-columns: repeat(6, 1fr);
    gap: 2px;
  }
  .t6 .th {
    padding: 3px 2px 2px;
    font-size: 10.5px;
    letter-spacing: -0.01em;
  }
  .t6 .thv {
    height: 30px;
  }
  .th.now .thv {
    outline: 2px solid var(--acc);
    outline-offset: 1px;
  }
  .perm {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    padding: 4px 0;
    margin: 6px 0;
  }
  .lkn {
    font-size: 12px;
    color: var(--mut);
    margin-top: 12px;
    line-height: 1.6;
  }
  .lkn.tight {
    margin-top: 5px;
  }
  .acct {
    margin-right: 10px;
    white-space: nowrap;
  }
  .acts {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 10px;
    font-size: 12px;
    color: var(--mut);
  }
</style>
