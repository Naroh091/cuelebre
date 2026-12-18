<script lang="ts">
  // Asistente: preguntas sobre el propio correo. Busca y lee con las mismas herramientas y permisos que un agente externo,
  // y antes de cambiar nada enseña lo que va a hacer y espera. Lo que responde se pinta como texto: ni enlaces ni imágenes.
  import { ai, pieces } from '../lib/ai.svelte';
  import { app } from '../lib/app.svelte';
  import { errorText, type AiAnswer } from '../lib/api';
  import { ui } from '../lib/ui.svelte';
  import Icon from './Icon.svelte';

  type Turn = { q: string; a: string; steps: { label: string; done: boolean }[]; busy: boolean; cut: boolean; error: string | null; token: number };

  let turns = $state<Turn[]>([]);
  let question = $state('');
  let chat = $state(1);
  let field = $state<HTMLTextAreaElement>();
  let log = $state<HTMLDivElement>();
  let stop: (() => void) | null = null;
  const busy = $derived(turns.some((t) => t.busy));
  const allowed = $derived(app.accounts.filter((a) => ai.allows(a.id)));
  const STARTERS = ['¿Qué tengo pendiente de responder?', '¿Qué facturas han llegado este mes?', '¿De qué hablé por última vez con…?'];

  $effect(() => {
    field?.focus();
    return () => stop?.();
  });
  // Lo último, siempre a la vista.
  $effect(() => {
    void turns.at(-1)?.a;
    void turns.at(-1)?.steps.length;
    void ai.confirms.length;
    log?.scrollTo({ top: log.scrollHeight });
  });

  function run(q: string, call: Parameters<typeof ai.run<AiAnswer>>[0]) {
    turns.push({ q, a: '', steps: [], busy: true, cut: false, error: null, token: 0 });
    // La copia reactiva: lo que se cambie en ella se ve.
    const turn = turns[turns.length - 1]!;
    const r = ai.run(call, (e) => {
      turn.token = e.token;
      if (e.text) turn.a += e.text;
      else if (e.tool && e.done === false) turn.steps.push({ label: e.label ?? 'Consultando el correo', done: false });
      else if (e.tool) {
        const open = turn.steps.find((s) => !s.done);
        if (open) open.done = true;
      }
    });
    stop = r.stop;
    r.done
      .then((answer) => {
        turn.a = answer.text;
        turn.cut = answer.cut;
      })
      .catch((e) => (turn.error = errorText(e)))
      .finally(() => {
        turn.busy = false;
        for (const s of turn.steps) s.done = true;
        stop = null;
      });
  }

  function ask(text = question) {
    const q = text.trim();
    if (!q || busy) return;
    question = '';
    const ids = app.accounts.map((a) => a.id);
    const id = chat;
    run(q, (b, token) => b.aiAsk(id, q, ids, token));
  }

  function digest() {
    if (busy) return;
    const ids = app.accounts.map((a) => a.id);
    run('¿Qué hay en mi bandeja de entrada?', async (b, token) => ({ text: await b.aiDigest(ids, token), cut: false }));
  }

  function restart() {
    stop?.();
    void ai.forget(chat);
    chat += 1;
    turns = [];
    field?.focus();
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      ask();
    } else if (e.key === 'Escape') {
      e.stopPropagation();
      if (busy) stop?.();
      else ai.askOpen = false;
    }
  }
</script>

<aside class="dock veiled" aria-label="Asistente">
  <div class="dhead">
    <h2><Icon name="spark" size={14} /> Asistente</h2>
    <span>
      {#if turns.length}<button class="ib" onclick={restart} aria-label="Empezar otra conversación" title="Empezar otra conversación"><Icon name="plus" /></button>{/if}
      <button class="ib" onclick={() => (ai.askOpen = false)} aria-label="Cerrar el asistente"><Icon name="x" /></button>
    </span>
  </div>
  {#if !ai.ready}
    <div class="dbody">
      <p class="hint">Pregunta por tu correo con tus propias palabras. Para eso hace falta un servicio de IA: el tuyo, con tu clave, o uno que funcione en este equipo.</p>
      <button class="btn" onclick={() => (ui.prefs = 'ai')}>Configurar la IA</button>
    </div>
  {:else if !allowed.length}
    <div class="dbody">
      <p class="hint">Todavía no has dado permiso para usar la IA con ninguna cuenta. Sin él, Cuelebre no envía a nadie lo que dicen tus correos.</p>
      <button class="btn" onclick={() => (ui.prefs = 'ai')}>Elegir cuentas</button>
    </div>
  {:else}
    <div class="dbody scroll" bind:this={log}>
      {#if !turns.length}
        <p class="hint">Busco y leo en {allowed.length === 1 ? allowed[0]?.email : `${allowed.length} cuentas`} para responderte. No envío correo, y antes de guardar un borrador te enseño lo que voy a hacer.</p>
        <div class="starters">
          <button onclick={digest}>¿Qué hay en mi bandeja de entrada?</button>
          {#each STARTERS as s (s)}<button onclick={() => (s.endsWith('…?') ? ((question = s.slice(0, -2)), field?.focus()) : ask(s))}>{s}</button>{/each}
        </div>
      {/if}
      {#each turns as t, i (i)}
        <p class="q">{t.q}</p>
        {#if t.steps.length}
          <ul class="steps">
            {#each t.steps as s, j (j)}<li class:done={s.done}><Icon name={s.done ? 'check' : 'sync'} size={12} spin={!s.done} /> {s.label}</li>{/each}
          </ul>
        {/if}
        {#each ai.confirms.filter((c) => c.token === t.token && t.busy) as c (c.id)}
          <div class="confirm" role="group" aria-label="Permiso para el asistente">
            <b>{c.summary}</b>
            <pre>{c.detail}</pre>
            <div>
              <button class="btn sm pri" onclick={() => ai.answer(c, true)}>Permitir</button>
              <button class="btn sm" onclick={() => ai.answer(c, false)}>No</button>
            </div>
          </div>
        {/each}
        {#if t.a}
          <p class="a">{#each pieces(t.a) as p, j (j)}{#if 'thread' in p}<button class="cite" onclick={() => app.revealThread(p.thread)} title="Abrir la conversación en la que se basa">ver correo</button>{:else}{p.text}{/if}{/each}</p>
        {:else if t.busy && !t.steps.length}
          <p class="a wait"><Icon name="sync" size={13} spin /> Pensando…</p>
        {/if}
        {#if t.cut}<p class="aside">La respuesta se ha quedado a medias. Prueba a preguntar algo más concreto.</p>{/if}
        {#if t.error}<p class="aside bad" role="alert">{t.error}</p>{/if}
      {/each}
    </div>
    <form
      class="ask"
      onsubmit={(e) => {
        e.preventDefault();
        ask();
      }}
    >
      <textarea bind:this={field} bind:value={question} rows="2" placeholder="Pregunta por tu correo…" aria-label="Pregunta" onkeydown={onKey}></textarea>
      {#if busy}
        <button type="button" class="ib" onclick={() => stop?.()} aria-label="Parar la respuesta" title="Parar"><Icon name="stop" /></button>
      {:else}
        <button class="ib send" disabled={!question.trim()} aria-label="Preguntar" title="Preguntar (Intro)"><Icon name="send" /></button>
      {/if}
    </form>
  {/if}
</aside>

<style>
  .dock {
    width: 360px;
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    background-color: var(--bg2);
    border-radius: var(--r3);
    margin: 4px 0 6px;
    overflow: hidden;
    position: relative;
  }
  :global(:root[data-reach='muy']) .dock {
    background-color: color-mix(in srgb, var(--bg2) 90%, transparent);
  }
  .dhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 8px 4px 14px;
  }
  .dhead .ib {
    color: var(--ink);
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 6px;
    font: 600 12.5px var(--ui);
    color: var(--ink2);
  }
  .dbody {
    flex: 1;
    min-height: 0;
    padding: 8px 14px 14px;
  }
  .hint {
    color: var(--mut);
    line-height: 1.55;
    margin-bottom: 12px;
  }
  .starters {
    display: grid;
    gap: 2px;
    margin: 0 -6px;
  }
  .starters button {
    text-align: left;
    padding: 6px;
    color: var(--ink2);
  }
  .starters button:hover {
    background: var(--bg1);
    color: var(--ink);
  }
  .q {
    font-weight: 600;
    margin: 16px 0 6px;
    overflow-wrap: anywhere;
  }
  .q:first-child {
    margin-top: 2px;
  }
  .a {
    white-space: pre-wrap;
    line-height: 1.55;
    overflow-wrap: anywhere;
  }
  .wait {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--mut);
  }
  .steps {
    list-style: none;
    margin: 0 0 6px;
    padding: 0;
    font-size: 12.5px;
    color: var(--ink2);
  }
  .steps li {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 1px 0;
    overflow-wrap: anywhere;
  }
  .steps li.done {
    color: var(--mut);
  }
  .cite {
    display: inline;
    margin: 0 2px;
    padding: 0 6px;
    border-radius: 999px;
    background: var(--acc-soft);
    color: var(--acc-text);
    font-size: 12px;
    font-weight: 500;
    white-space: nowrap;
  }
  .cite:hover {
    text-decoration: underline;
  }
  .confirm {
    margin: 8px 0;
    padding: 10px 12px;
    border: 1px solid var(--acc);
    border-radius: var(--r2);
  }
  .confirm pre {
    font: inherit;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    color: var(--ink2);
    max-height: 180px;
    overflow: auto;
    margin: 6px 0 10px;
  }
  .confirm div {
    display: flex;
    gap: 8px;
  }
  .aside {
    margin-top: 6px;
    font-size: 12.5px;
    color: var(--mut);
  }
  .bad {
    color: var(--bad);
  }
  .ask {
    display: flex;
    align-items: flex-end;
    gap: 4px;
    margin: 0 10px 10px;
    padding: 6px 6px 6px 10px;
    border: 1px solid var(--line);
    border-radius: var(--r2);
  }
  .ask:focus-within {
    border-color: var(--acc);
  }
  textarea {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: 0;
    background: none;
    resize: none;
    font: inherit;
    color: var(--ink);
    line-height: 1.4;
  }
  .send:not(:disabled) {
    color: var(--acc-text);
  }
  @media (max-width: 1279px) {
    .dock {
      position: absolute;
      right: 8px;
      top: 0;
      bottom: 0;
      z-index: 30;
      box-shadow: var(--shadow2);
    }
  }
</style>
