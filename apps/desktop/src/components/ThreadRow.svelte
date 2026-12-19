<script lang="ts">
  // Fila plana de una conversación: avatar, participantes, asunto, extracto y marcas.
  import { CATEGORY, ai } from '../lib/ai.svelte';
  import { app } from '../lib/app.svelte';
  import type { Thread } from '../lib/api';
  import { compose } from '../lib/compose.svelte';
  import { accountColor, addrName, folderIcon, folderName, initials, relTime, shortName } from '../lib/format';
  import { KEYS } from '../lib/shortcuts';
  import { ui, type MenuItem } from '../lib/ui.svelte';
  import { swipe } from '../lib/swipe';
  import Icon from './Icon.svelte';
  import Marked from './Marked.svelte';

  /** `kids`: debajo van sus correos, y la fila y ellos se ven como un solo bloque. */
  let { thread: t, open, cursor, showAccount, kids = false }: { thread: Thread; open: boolean; cursor: boolean; showAccount: boolean; kids?: boolean } = $props();

  const others = $derived(t.participants.filter((p) => !app.isSelf(p)));
  const names = $derived.by(() => {
    if (!others.length) return 'Tú';
    if (others.length === 1 && others[0]) return addrName(others[0]);
    const shown = others.slice(0, 3).map(shortName).join(', ');
    return others.length > 3 ? `${shown} y ${others.length - 3} más` : shown;
  });
  const unread = $derived(t.unreadCount > 0);
  const flagged = $derived(t.flaggedCount > 0);
  const account = $derived(app.account(t.accountId));
  /** Lo que la IA ha dicho de la conversación, si se ha clasificado. */
  const sorted = $derived(ai.config?.triage ? ai.triage[t.id] : undefined);
  const label = $derived(
    [names, t.subject || 'sin asunto', unread && 'no leído', flagged && 'destacado', t.attachmentCount > 0 && 'con adjunto', showAccount && account && `cuenta ${account.email}`]
      .filter(Boolean)
      .join(', '),
  );

  function show() {
    // Puede estar ya abierta, debajo de lo que se está escribiendo.
    if (open) compose.park();
    void app.open(t);
  }

  /** Abre la conversación y responde a su último mensaje. */
  async function respond(mode: 'reply' | 'replyAll' | 'forward') {
    if (open) compose.park();
    await app.open(t);
    compose.respondLast(mode);
  }

  /** Botón derecho (o la tecla de menú): lo que se suele hacer con una conversación, sin abrirla antes. */
  function menu(e: MouseEvent) {
    e.preventDefault();
    const row = e.currentTarget as HTMLElement;
    // Con el teclado no hay puntero: sale pegado a la fila.
    const box = row.getBoundingClientRect();
    const [x, y] = e.clientX || e.clientY ? [e.clientX, e.clientY] : [box.left + 48, box.top + 28];
    app.cursorKey = `${t.accountId}:${t.id}`;
    const items: MenuItem[] = [
      { label: 'Responder', icon: 'reply', hint: KEYS.reply, run: () => void respond('reply') },
      { label: 'Responder a todos', icon: 'replyall', hint: KEYS.replyAll, run: () => void respond('replyAll') },
      { label: 'Reenviar', icon: 'forward', hint: 'F', run: () => void respond('forward') },
      { label: unread ? 'Marcar como leído' : 'Marcar como no leído', icon: 'mail', hint: 'U', sep: true, run: () => void app.toggleSeen(t) },
      { label: flagged ? 'Quitar de destacados' : 'Destacar', icon: 'star', hint: 'S', run: () => void app.toggleFlag(t) },
    ];
    if (app.canArchive(t)) items.push({ label: 'Archivar', icon: 'archive', hint: 'E', sep: true, run: () => void app.archive(t) });
    const targets = app.moveTargets(t);
    if (targets.length)
      items.push({
        label: 'Mover a…',
        icon: 'move',
        hint: 'V',
        sep: !app.canArchive(t),
        run: () =>
          ui.openMenuAt(
            x,
            y,
            row,
            targets.map((f) => ({ label: folderName(f), icon: folderIcon(f), run: () => void app.moveTo(t, f) })),
            'Mover a',
          ),
      });
    items.push({ label: 'Eliminar', icon: 'trash', hint: KEYS.trash, danger: true, run: () => void app.trash(t) });
    ui.openMenuAt(x, y, row, items);
  }

  function onKey(e: KeyboardEvent) {
    if (e.target !== e.currentTarget) return;
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      e.stopPropagation();
      show();
    }
  }
</script>

<div
  class="row"
  use:swipe={() => t}
  class:unread
  class:sel={open}
  class:fam={kids}
  class:cur={cursor}
  role="option"
  aria-selected={open}
  aria-label={label}
  tabindex={cursor || open ? 0 : -1}
  data-cursor={cursor ? '' : undefined}
  onclick={show}
  oncontextmenu={menu}
  onkeydown={onKey}
  onfocus={() => (app.cursorKey = `${t.accountId}:${t.id}`)}
>
  <span class="av" aria-hidden="true">{initials(others[0])}</span>
  <div class="body">
    <div class="r1">
      <span class="from">{#if unread}<i class="ud"></i>{/if}{names}</span>
      {#if t.messageCount > 1}<span class="cnt" title={`${t.messageCount} mensajes en el hilo`}>{t.messageCount}</span>{/if}
      <time>{relTime(t.lastDate)}</time>
    </div>
    <div class="subj">{#if t.markedSubject}<Marked text={t.markedSubject} />{:else}{t.subject || '(sin asunto)'}{/if}</div>
    <div class="r3">
      <span class="snip">{#if sorted && sorted.category !== 'informative'}<span class="kind" class:hot={sorted.category === 'needs_reply'} title={sorted.gist || undefined}>{CATEGORY[sorted.category]}</span>{/if}{#if t.excerpt}<Marked text={t.excerpt} />{:else if t.meaning}<span class="kind why" title="No tiene las palabras que has escrito, pero habla de lo mismo">Por significado</span>{t.meaning}{:else}{t.snippet}{/if}</span>
      <span class="marks">
        {#if t.attachmentCount > 0}<span title="Con adjunto"><Icon name="clip" size={13} /></span>{/if}
        {#if showAccount && account}<i class="acc-dot" style:--dot={accountColor(app.accountIndex(t.accountId))} title={`Cuenta ${account.email}`}></i>{/if}
        <button
          class="starb"
          aria-pressed={flagged}
          aria-label={flagged ? 'Quitar de destacados' : 'Destacar'}
          title={flagged ? 'Quitar de destacados' : 'Destacar'}
          tabindex="-1"
          onclick={(e) => {
            e.stopPropagation();
            void app.toggleFlag(t);
          }}
        >
          <Icon name="star" size={14} filled={flagged} />
        </button>
      </span>
    </div>
  </div>
</div>

<style>
  /* Lo que la IA dice que es: una palabra delante del extracto */
  .kind {
    margin-right: 6px;
    padding: 0 6px;
    border-radius: 999px;
    background: var(--bg3);
    color: var(--ink2);
    font-size: 11.5px;
    font-weight: 500;
  }
  .kind.why {
    background: none;
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .kind.hot {
    background: var(--acc-soft);
    color: var(--acc-text);
  }
  .row {
    display: grid;
    grid-template-columns: 32px minmax(0, 1fr);
    gap: 0 10px;
    align-items: start;
    padding: 11px 8px 11px 6px;
    border-radius: 8px;
    cursor: default;
    position: relative;
    outline-offset: -2px;
  }
  .row:hover,
  .row.cur {
    background: var(--bg3);
  }
  .row.sel {
    background: var(--acc-soft);
  }
  .row.fam {
    border-radius: 8px 8px 0 0;
  }
  /* El cursor del teclado se distingue de la fila abierta con un filete */
  .row.cur {
    box-shadow: inset 2px 0 0 var(--acc);
  }
  /* Divisor entre filas, alineado con el texto */
  :global(.row) + .row::before {
    content: '';
    position: absolute;
    top: 0;
    left: 48px;
    right: 8px;
    height: 1px;
    background: var(--line);
  }
  .av {
    margin-top: 3px;
  }
  .row.sel .av {
    background: var(--bg2);
  }
  .body {
    min-width: 0;
  }
  .r1 {
    display: flex;
    align-items: baseline;
    gap: 6px;
  }
  .from {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink2);
  }
  .ud {
    display: inline-block;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--acc);
    margin-right: 6px;
    vertical-align: 1px;
  }
  .cnt {
    font-size: 11.5px;
    color: var(--mut);
    background: var(--bg3);
    border-radius: 999px;
    padding: 0 6px;
    font-variant-numeric: tabular-nums;
  }
  .row.sel .cnt,
  .row:hover .cnt,
  .row.cur .cnt {
    background: var(--bg2);
  }
  time {
    font-size: 12px;
    color: var(--mut);
    white-space: nowrap;
  }
  .subj {
    margin-top: 1px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink2);
  }
  .unread .from,
  .unread .subj {
    color: var(--ink);
    font-weight: 600;
  }
  .r3 {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .snip {
    flex: 1;
    min-width: 0;
    color: var(--mut);
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row.sel .snip,
  .row.sel time {
    color: var(--ink2);
  }
  .marks {
    display: flex;
    gap: 5px;
    align-items: center;
    flex: none;
    color: var(--mut);
  }
  .marks .acc-dot {
    width: 7px;
    height: 7px;
  }
  .starb {
    width: 18px;
    height: 18px;
    display: grid;
    place-items: center;
    color: var(--mut);
    border-radius: 5px;
    opacity: 0;
  }
  .row:hover .starb,
  .row:focus-within .starb,
  .row.cur .starb,
  .starb[aria-pressed='true'] {
    opacity: 1;
  }
  .starb[aria-pressed='true'] {
    color: var(--star);
  }
  :global(:root[data-density='compacta']) .row {
    grid-template-columns: 26px minmax(0, 1fr);
    gap: 0 9px;
    padding: 5px 8px 5px 6px;
  }
  :global(:root[data-density='compacta']) .row .av {
    width: 26px;
    height: 26px;
    font-size: 10px;
  }
  :global(:root[data-density='compacta'] .row) + .row::before {
    left: 41px;
  }
</style>
