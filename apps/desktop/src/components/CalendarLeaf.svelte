<script lang="ts">
  // Fecha real de hoy como hoja de calendario, con las fichas del día a su derecha en dos alturas.
  import { app } from '../lib/app.svelte';
  import { today } from '../lib/format';

  let now = $state(new Date());
  $effect(() => {
    // La hoja cambia sola al pasar la medianoche.
    const iv = setInterval(() => (now = new Date()), 60_000);
    return () => clearInterval(iv);
  });
  const t = $derived(today(now));

  type Chip = { n: number; label: string; go: () => void };
  /** Solo fichas con dato real: no leídos en las bandejas y borradores guardados. */
  const chips = $derived.by(() => {
    const out: Chip[] = [];
    if (app.inboxUnread > 0) out.push({ n: app.inboxUnread, label: 'sin leer', go: () => app.go({ kind: 'folder', accountId: null, folderId: null }) });
    for (const a of app.accounts) {
      const d = app.roleFolder(a.id, 'drafts');
      const n = (d?.total ?? 0) + app.localDrafts.filter((x) => x.accountId === a.id).length;
      if (d && n > 0 && out.length < 2) out.push({ n, label: n === 1 ? 'borrador' : 'borradores', go: () => app.go({ kind: 'folder', accountId: a.id, folderId: d.id }) });
    }
    return out;
  });
</script>

<div class="dayline" aria-label="Hoy">
  <div class="cal" title={t.long}>
    <span class="leaf" aria-hidden="true">{t.day}</span>
    <span class="cw" aria-hidden="true">
      <b><span class="long">{t.weekday}</span><span class="short">{t.weekdayShort}</span></b>
      <span><span class="long">{t.month}</span><span class="short">{t.monthShort}</span></span>
    </span>
    <span class="sr">Hoy es {t.long}</span>
  </div>
  {#if chips.length}
    <div class="dstack">
      {#each chips as c (c.label)}
        <button class="dchip" onclick={c.go}><b>{c.n}</b> {c.label}</button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .dayline {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
    height: 48px;
    padding-right: 12px;
    border-right: 1px solid var(--line);
    overflow: hidden;
    white-space: nowrap;
  }
  .cal {
    display: flex;
    align-items: center;
    gap: 9px;
    flex: none;
  }
  .leaf {
    width: 44px;
    height: 46px;
    border-radius: 9px;
    background: var(--bg2);
    display: grid;
    place-items: center;
    font: 700 27px/1 var(--serif);
    letter-spacing: -0.01em;
    font-variant-numeric: lining-nums;
    color: var(--ink);
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.16);
    position: relative;
    overflow: hidden;
  }
  /* Esquina doblada con el color de acento */
  .leaf::after {
    content: '';
    position: absolute;
    right: 0;
    bottom: 0;
    width: 12px;
    height: 12px;
    background: linear-gradient(135deg, var(--acc) 50%, var(--bg0) 50%);
    border-top-left-radius: 3px;
  }
  .cw {
    display: grid;
    line-height: 1.2;
  }
  .cw b {
    font: 600 14.5px var(--serif);
    color: var(--ink);
  }
  .cw > span {
    font-size: 12px;
    color: var(--ink2);
  }
  .short {
    display: none;
  }
  .dstack {
    display: grid;
    gap: 3px;
    align-content: center;
    justify-items: start;
    min-width: 0;
  }
  .dchip {
    font-size: 12.5px;
    line-height: 19px;
    padding: 1px 0;
    border-radius: 4px;
    color: var(--ink2);
  }
  .dchip b {
    color: var(--ink);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .dchip:hover {
    color: var(--ink);
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  @media (max-width: 1399px) {
    .long {
      display: none;
    }
    .short {
      display: inline;
    }
  }
  :global(:root[data-density='compacta']) .dayline {
    height: 42px;
  }
  :global(:root[data-density='compacta']) .leaf {
    width: 38px;
    height: 40px;
    font-size: 23px;
  }
  :global(:root[data-density='compacta']) .dstack {
    gap: 1px;
  }
</style>
