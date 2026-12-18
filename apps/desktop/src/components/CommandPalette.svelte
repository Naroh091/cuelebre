<script lang="ts">
  // Paleta de órdenes: solo las que existen de verdad (carpetas, apariencia, acciones sobre el hilo, buscar, cuentas).
  import { ai } from '../lib/ai.svelte';
  import { app } from '../lib/app.svelte';
  import { compose } from '../lib/compose.svelte';
  import { folderIcon, folderName } from '../lib/format';
  import { look } from '../lib/look.svelte';
  import { SCENES, THEMES, type ThemeKey } from '../lib/scene';
  import { ui } from '../lib/ui.svelte';
  import { KEYS } from '../lib/shortcuts';
  import Icon from './Icon.svelte';

  type Cmd = { label: string; icon: string; key?: string; run: () => void };

  let query = $state('');
  let hi = $state(0);
  let input = $state<HTMLInputElement>();
  let listEl = $state<HTMLUListElement>();
  const back = document.activeElement instanceof HTMLElement ? document.activeElement : null;

  const norm = (s: string) => s.toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '');

  const commands = $derived.by((): Cmd[] => {
    const out: Cmd[] = [];
    const t = app.activeThread;
    if (t) {
      const about = `«${t.subject || 'sin asunto'}»`;
      if (app.archiveFolder(t.accountId)) out.push({ label: `Archivar ${about}`, icon: 'archive', key: 'E', run: () => void app.archive(t) });
      out.push({ label: `Eliminar ${about}`, icon: 'trash', key: '#', run: () => void app.trash(t) });
      out.push({ label: t.flaggedCount ? `Quitar de destacados ${about}` : `Destacar ${about}`, icon: 'star', key: 'S', run: () => void app.toggleFlag(t) });
      out.push({ label: t.unreadCount ? `Marcar como leído ${about}` : `Marcar como no leído ${about}`, icon: 'mail', key: 'U', run: () => void app.toggleSeen(t) });
      for (const f of app.sortedFolders(t.accountId)) {
        if (f.role === null || f.role === 'junk' || f.role === 'inbox') out.push({ label: `Mover ${about} a ${folderName(f)}`, icon: 'move', run: () => void app.moveTo(t, f) });
      }
    }
    if (app.accounts.length) out.push({ label: 'Redactar un mensaje nuevo', icon: 'draft', key: KEYS.new, run: () => compose.startNew() });
    if (app.openThread && app.messages.length) {
      out.push({ label: 'Responder', icon: 'reply', key: KEYS.reply, run: () => compose.respondLast('reply') });
      out.push({ label: 'Responder a todos', icon: 'replyall', key: KEYS.replyAll, run: () => compose.respondLast('replyAll') });
      out.push({ label: 'Reenviar', icon: 'forward', key: 'F', run: () => compose.respondLast('forward') });
    }
    if (app.accounts.length) {
      out.push({ label: 'Buscar en el correo', icon: 'search', key: '/', run: () => document.getElementById('q')?.focus() });
      if (app.accounts.length > 1) out.push({ label: 'Ir a: Todas las cuentas', icon: 'inbox', run: () => void app.go({ kind: 'folder', accountId: null, folderId: null }) });
      for (const a of app.accounts) {
        for (const f of app.sortedFolders(a.id)) {
          out.push({ label: `Ir a: ${folderName(f)}${app.accounts.length > 1 ? ` (${a.email})` : ''}`, icon: folderIcon(f), run: () => void app.go({ kind: 'folder', accountId: a.id, folderId: f.id }) });
        }
      }
      out.push({ label: app.personOpen ? 'Ocultar la ficha de la persona' : 'Mostrar la ficha de la persona', icon: 'user', run: () => (app.personOpen = !app.personOpen) });
    }
    out.push({ label: 'Asistente: preguntar por tu correo', icon: 'spark', run: () => (ai.askOpen = true) });
    out.push({ label: 'Preferencias', icon: 'sliders', key: KEYS.prefs, run: () => (ui.prefs = 'general') });
    out.push({ label: 'Preferencias: IA', icon: 'spark', run: () => (ui.prefs = 'ai') });
    out.push({ label: 'Preferencias: firma y nombre del remitente', icon: 'sliders', run: () => (ui.prefs = 'accounts') });
    out.push({ label: 'Apariencia: abrir el panel', icon: 'brush', run: () => (look.panelOpen = true) });
    out.push({ label: 'Apariencia: modo claro', icon: 'sun', run: () => look.set('mode', 'light') });
    out.push({ label: 'Apariencia: modo oscuro', icon: 'moon', run: () => look.set('mode', 'dark') });
    out.push({ label: 'Apariencia: modo como el sistema', icon: 'sun', run: () => look.set('mode', 'auto') });
    out.push({ label: `Apariencia: densidad ${look.look.density === 'comoda' ? 'compacta' : 'cómoda'}`, icon: 'brush', run: () => look.set('density', look.look.density === 'comoda' ? 'compacta' : 'comoda') });
    for (const [k, th] of Object.entries(THEMES) as [ThemeKey, { n: string }][]) out.push({ label: `Apariencia: color ${th.n}`, icon: 'brush', run: () => look.set('color', k) });
    for (const [k, n] of SCENES) out.push({ label: `Apariencia: escena ${n}`, icon: 'brush', run: () => look.set('scene', k) });
    out.push({ label: 'Apariencia: ver pasar el día', icon: 'clock', run: () => look.playDay() });
    if (app.canAddGmail) out.push({ label: 'Cuentas: añadir una cuenta de Gmail', icon: 'plus', run: () => void app.addGmail() });
    for (const a of app.accounts) {
      out.push({
        label: `Cuentas: quitar ${a.email} de este equipo`,
        icon: 'trash',
        run: () => app.askRemoveAccount(a.id),
      });
    }
    return out;
  });

  const shown = $derived.by(() => {
    const words = norm(query).split(/\s+/).filter(Boolean);
    return commands.filter((c) => words.every((w) => norm(c.label).includes(w)));
  });

  function close(refocus = true) {
    app.paletteOpen = false;
    if (refocus) back?.focus();
  }
  function run(c: Cmd | undefined) {
    if (!c) return;
    close();
    c.run();
  }
  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      close();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const n = shown.length;
      if (n) hi = (hi + (e.key === 'ArrowDown' ? 1 : n - 1)) % n;
      queueMicrotask(() => listEl?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' }));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      run(shown[hi]);
    } else if (e.key === 'Tab') {
      e.preventDefault(); // el foco no sale de la paleta
    }
  }

  $effect(() => input?.focus());
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="pal" role="dialog" aria-modal="true" aria-label="Paleta de órdenes">
    <input
      bind:this={input}
      bind:value={query}
      type="text"
      role="combobox"
      aria-expanded="true"
      aria-controls="pal-list"
      aria-activedescendant={shown.length ? `pal-${hi}` : undefined}
      aria-label="Escribe una orden"
      placeholder="Escribe una orden…"
      autocomplete="off"
      spellcheck="false"
      oninput={() => (hi = 0)}
      onkeydown={onKey}
    />
    <ul id="pal-list" role="listbox" aria-label="Órdenes" bind:this={listEl}>
      {#each shown as c, i (c.label)}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <li id={`pal-${i}`} role="option" aria-selected={i === hi} onclick={() => run(c)} onpointermove={() => (hi = i)}>
          <Icon name={c.icon} /><span>{c.label}</span>{#if c.key}<kbd>{c.key}</kbd>{/if}
        </li>
      {:else}
        <li class="none" role="option" aria-selected="false" aria-disabled="true">Ninguna orden coincide.</li>
      {/each}
    </ul>
    <div class="hint"><span><kbd>↑</kbd> <kbd>↓</kbd> moverte</span><span><kbd>Intro</kbd> ejecutar</span><span><kbd>Esc</kbd> cerrar</span></div>
  </div>
</div>

<style>
  .pal {
    width: min(600px, 92vw);
    background: var(--bg2);
    border: 1px solid var(--line);
    border-radius: var(--r3);
    box-shadow: var(--shadow2);
    overflow: hidden;
  }
  input {
    width: 100%;
    border: 0;
    border-bottom: 1px solid var(--line2);
    background: none;
    padding: 14px 16px;
    font-size: 16px;
    outline: 0;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 6px;
    max-height: 46vh;
    overflow: auto;
    scrollbar-width: thin;
  }
  li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 7px 10px;
    border-radius: var(--r1);
    cursor: default;
  }
  li[aria-selected='true'] {
    background: var(--acc-soft);
    color: var(--acc-text);
  }
  li span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .none {
    color: var(--mut);
  }
  .hint {
    display: flex;
    gap: 14px;
    padding: 7px 14px;
    border-top: 1px solid var(--line2);
    color: var(--mut);
    font-size: 12px;
  }
</style>
