<script lang="ts">
  // Omnibarra: busca mientras escribes (con una espera breve) y enseña los primeros resultados.
  // Intro lleva todos los resultados a la lista.
  import { app, threadKey } from '../lib/app.svelte';
  import { api, errorText, type Address, type Thread } from '../lib/api';
  import { settings } from '../lib/settings.svelte';
  import { addrName, relTime } from '../lib/format';
  import Icon from './Icon.svelte';
  import Marked from './Marked.svelte';

  const WAIT = 250;
  let query = $state('');
  let results = $state<Thread[]>([]);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let open = $state(false);
  let hi = $state(-1);
  let input: HTMLInputElement;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let token = 0;

  const q = $derived(query.trim());
  /** Personas que encajan con lo que se está escribiendo detrás de `de:` o `para:`. */
  let people = $state<Address[]>([]);
  const PERSON = /(^|\s)(-?(?:de|para|from|to):)(\S*)$/i;

  function pickPerson(a: Address) {
    query = query.replace(PERSON, (_m, lead: string, filter: string) => `${lead}${filter}${a.email} `);
    people = [];
    input.focus();
    onInput();
  }

  /** Apunta lo buscado, para ofrecerlo la próxima vez. */
  function remember(text: string) {
    const next = [text, ...settings.values.recentSearches.filter((x) => x !== text)].slice(0, 6);
    void settings.set('recentSearches', next);
  }

  function again(text: string) {
    query = text;
    void showAll();
  }


  /** Filtros que se pueden escribir, con un ejemplo. Los que acaban en dos puntos esperan algo detrás. */
  const FILTERS: [string, string][] = [
    ['de:', 'quien lo envía'],
    ['para:', 'a quien va'],
    ['asunto:', 'solo en el asunto'],
    ['es:noleido', 'sin leer'],
    ['es:destacado', 'con estrella'],
    ['tiene:adjunto', 'con ficheros'],
    ['desde:', 'ayer, 7d, 2026-01-31'],
    ['antes:', 'una fecha'],
    ['en:', 'una carpeta, papelera, todo'],
  ];

  function addFilter(filter: string) {
    query = `${query.trimEnd()} ${filter}`.trimStart() + (filter.endsWith(':') ? '' : ' ');
    input.focus();
    onInput();
  }

  function onInput() {
    clearTimeout(timer);
    hi = -1;
    error = null;
    if (!q) {
      busy = false;
      results = [];
      return;
    }
    open = true;
    busy = true;
    const mine = ++token;
    const typed = PERSON.exec(query)?.[3];
    if (typed === undefined) people = [];
    else
      void api()
        .then((b) => b.suggestAddresses(typed, 4))
        .then((found) => mine === token && (people = found))
        .catch(() => {});
    timer = setTimeout(async () => {
      try {
        const r = await app.search(q, 8);
        if (mine === token) results = r;
        // Lo que se parece a lo buscado llega algo después y se suma.
        void app.searchMeaning(q, 8).then((better) => {
          if (better && mine === token) results = better;
        });
      } catch (e) {
        if (mine === token) error = errorText(e);
      } finally {
        if (mine === token) busy = false;
      }
    }, WAIT);
  }

  async function showAll(pick?: Thread) {
    if (!q) return;
    open = false;
    remember(q);
    await app.go({ kind: 'search', query: q });
    const t = pick && app.threads.find((x) => threadKey(x) === threadKey(pick));
    if (t) void app.open(t);
    input.blur();
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      if (open) open = false;
      else input.blur();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (!results.length) return;
      e.preventDefault();
      open = true;
      hi = (hi + (e.key === 'ArrowDown' ? 1 : -1) + results.length + 1) % (results.length + 1);
      if (hi === results.length) hi = -1;
    } else if (e.key === 'Enter') {
      e.preventDefault();
      void showAll(results[hi]);
    }
  }

  const who = (t: Thread) => t.participants.filter((p) => !app.isSelf(p)).slice(0, 2).map(addrName).join(', ') || 'Tú';
</script>

<div class="wrap">
  <div class="search" role="search">
    <Icon name="search" size={18} />
    <input
      bind:this={input}
      bind:value={query}
      id="q"
      type="text"
      autocomplete="off"
      spellcheck="false"
      role="combobox"
      aria-expanded={open && !!q}
      aria-controls="q-results"
      aria-autocomplete="list"
      aria-activedescendant={hi >= 0 ? `q-r${hi}` : undefined}
      aria-label="Buscar en el correo"
      placeholder="Busca en tu correo"
      oninput={onInput}
      onkeydown={onKey}
      onfocus={() => (open = true)}
      onblur={() => setTimeout(() => (open = false), 120)}
    />
    {#if busy}<Icon name="sync" size={14} spin />{:else}<kbd>/</kbd>{/if}
  </div>
  {#if open && !q}
    <div class="spop hints">
      {#if settings.values.recentSearches.length}
        <p class="msg">Has buscado hace poco:</p>
        <div class="filters">
          {#each settings.values.recentSearches as r (r)}<button class="filter" onmousedown={(e) => e.preventDefault()} onclick={() => again(r)}><Icon name="clock" size={13} />{r}</button>{/each}
        </div>
      {/if}
      <p class="msg">Escribe lo que recuerdes, o afina con filtros:</p>
      <div class="filters">
        {#each FILTERS as [filter, about] (filter)}
          <button class="filter" onmousedown={(e) => e.preventDefault()} onclick={() => addFilter(filter)}><code>{filter}</code>{about}</button>
        {/each}
      </div>
      <p class="msg small">Junta varios, pon <code>-</code> delante para excluir, <code>O</code> entre dos opciones y comillas para una frase exacta.</p>
    </div>
  {:else if open}
    <div class="spop" id="q-results" role="listbox" aria-label="Resultados de la búsqueda">
      {#if people.length}
        <div class="filters who">
          {#each people as a (a.email)}<button class="filter" onmousedown={(e) => e.preventDefault()} onclick={() => pickPerson(a)}><Icon name="user" size={13} />{a.name ? `${a.name}, ${a.email}` : a.email}</button>{/each}
        </div>
      {/if}
      {#if error}
        <p class="msg bad">{error}</p>
      {:else if !results.length}
        <p class="msg">{busy ? 'Buscando…' : `Nada coincide con «${q}».`}</p>
      {:else}
        {#each results as t, i (threadKey(t))}
          <button id={`q-r${i}`} class="res" class:hi={hi === i} role="option" aria-selected={hi === i} onmousedown={(e) => e.preventDefault()} onclick={() => showAll(t)}>
            <span class="s1">{#if t.markedSubject}<Marked text={t.markedSubject} />{:else}{t.subject || '(sin asunto)'}{/if}</span>
            <time>{relTime(t.lastDate)}</time>
            <span class="s2">{who(t)} · {#if t.excerpt}<Marked text={t.excerpt} />{:else if t.meaning}<i class="why">por significado</i> {t.meaning}{:else}{t.snippet}{/if}</span>
          </button>
        {/each}
        <button class="all" onmousedown={(e) => e.preventDefault()} onclick={() => showAll()}>Ver todos los resultados <kbd>Intro</kbd></button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .who {
    padding: 8px 10px 2px;
  }
  .why {
    font-style: normal;
    color: var(--acc-text);
  }
  .wrap {
    position: relative;
    width: 100%;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 38px;
    padding: 0 12px;
    background: var(--bg2);
    border: 1px solid var(--line);
    border-radius: 11px;
    color: var(--mut);
    font-size: 14px;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.06);
  }
  /* Con escena, la caja deja pasar un poco de la luz de la cabecera */
  :global(:root:not([data-reach='contenida']):not([data-scene='none'])) .search {
    background: color-mix(in srgb, var(--bg2) 82%, transparent);
  }
  :global(:root[data-density='compacta']) .search {
    height: 36px;
  }
  .search:focus-within {
    border-color: var(--acc);
    box-shadow: 0 0 0 3px var(--acc-soft);
    background: var(--bg2);
  }
  input {
    flex: 1;
    border: 0;
    background: none;
    outline: 0;
    min-width: 0;
    color: var(--ink);
  }
  input::placeholder {
    color: var(--mut);
  }
  .spop {
    position: absolute;
    top: 44px;
    left: 0;
    width: max(100%, 460px);
    max-height: 70vh;
    overflow: auto;
    background: var(--bg2);
    border: 1px solid var(--line);
    border-radius: var(--r3);
    box-shadow: var(--shadow2);
    z-index: 40;
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .res {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 2px 10px;
    text-align: left;
    padding: 7px 9px;
  }
  .res:hover,
  .res.hi {
    background: var(--acc-soft);
  }
  .s1 {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .s2 {
    grid-column: 1 / -1;
    color: var(--mut);
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  time {
    color: var(--mut);
    font-size: 12px;
  }
  .all {
    text-align: left;
    padding: 7px 9px;
    color: var(--acc-text);
    font-weight: 500;
  }
  .all:hover {
    background: var(--bg1);
  }
  .msg {
    padding: 10px 9px;
    color: var(--mut);
  }
  .msg.bad {
    color: var(--bad);
  }
  .msg.small {
    font-size: 12.5px;
    padding-top: 6px;
  }
  .filters {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: 2px;
  }
  .filter {
    display: flex;
    align-items: baseline;
    gap: 8px;
    text-align: left;
    padding: 6px 9px;
    color: var(--mut);
    font-size: 12.5px;
  }
  .filter:hover {
    background: var(--acc-soft);
  }
  code {
    font: 600 12.5px var(--ui);
    color: var(--ink);
  }
</style>
