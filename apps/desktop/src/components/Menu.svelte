<script lang="ts">
  // Menú flotante anclado a un botón (ver lib/ui.svelte.ts). Flechas, Intro y Esc.
  import { ui, type MenuItem } from '../lib/ui.svelte';
  import Icon from './Icon.svelte';

  let el = $state<HTMLDivElement>();
  const m = $derived(ui.menu);

  $effect(() => {
    if (!m) return;
    el?.querySelector<HTMLElement>('button')?.focus();
    const away = (e: PointerEvent) => !el?.contains(e.target as Node) && ui.closeMenu(false);
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  });

  function pick(item: MenuItem) {
    ui.closeMenu();
    item.run();
  }
  function onKey(e: KeyboardEvent) {
    const items = [...(el?.querySelectorAll<HTMLElement>('button') ?? [])];
    const i = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === 'Escape') ui.closeMenu();
    else if (e.key === 'ArrowDown') items[(i + 1) % items.length]?.focus();
    else if (e.key === 'ArrowUp') items[(i - 1 + items.length) % items.length]?.focus();
    else if (e.key === 'Tab') ui.closeMenu();
    else return;
    e.preventDefault();
    e.stopPropagation();
  }
</script>

{#if m}
  <div class="menu scroll" role="menu" tabindex="-1" aria-label={m.title ?? 'Opciones'} bind:this={el} onkeydown={onKey} style:top={`${m.y}px`} style:left={m.right ? 'auto' : `${m.x}px`} style:right={m.right ? `${m.x}px` : 'auto'}>
    {#if m.title}<div class="mt">{m.title}</div>{/if}
    {#each m.items as item (item.label)}
      {#if item.sep}<hr />{/if}
      <button role="menuitem" class:danger={item.danger} onclick={() => pick(item)}>
        {#if item.icon}<Icon name={item.icon} />{/if}<span>{item.label}</span>{#if item.hint}<kbd>{item.hint}</kbd>{/if}
      </button>
    {:else}
      <div class="mt">No hay opciones disponibles.</div>
    {/each}
  </div>
{/if}

<style>
  .menu {
    position: fixed;
    z-index: 90;
    min-width: 200px;
    max-width: 320px;
    max-height: 60vh;
    background: var(--bg2);
    border: 1px solid var(--line);
    border-radius: var(--r2);
    box-shadow: var(--shadow2);
    padding: 4px;
  }
  button {
    display: flex;
    gap: 8px;
    align-items: center;
    width: 100%;
    text-align: left;
    padding: 6px 9px;
  }
  button:hover,
  button:focus-visible {
    background: var(--acc-soft);
    color: var(--acc-text);
    outline: 0;
  }
  button.danger {
    color: var(--bad);
  }
  button.danger:hover,
  button.danger:focus-visible {
    background: var(--bad-bg);
    color: var(--bad);
  }
  hr {
    margin: 4px 6px;
    border: 0;
    border-top: 1px solid var(--line2);
  }
  kbd {
    margin-left: auto;
    padding-left: 16px;
    font: inherit;
    font-size: 12px;
    color: var(--mut);
  }
  .mt {
    font-size: 11.5px;
    color: var(--mut);
    padding: 5px 9px 2px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
