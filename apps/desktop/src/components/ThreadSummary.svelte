<script lang="ts">
  // Resumen de la conversación abierta: la entradilla del hilo, no un correo más. Solo se pide cuando el usuario lo
  // pide; el que ya hay se enseña sin gastar.
  import { ai } from '../lib/ai.svelte';
  import { api, errorText, type AiSummary, type Thread } from '../lib/api';
  import { app } from '../lib/app.svelte';
  import { relTime, shortName } from '../lib/format';
  import Icon from './Icon.svelte';

  let { thread: t }: { thread: Thread } = $props();
  let summary = $state<AiSummary | null>(null);
  /** Lo que va llegando mientras se escribe. */
  let live = $state('');
  let busy = $state(false);
  let error = $state<string | null>(null);
  let stop: (() => void) | null = null;
  const can = $derived(ai.allows(t.accountId));

  const parts = $derived(summary?.parts ?? null);
  /** Lo que se esperaba de ti deja de enseñarse en cuanto lo último del hilo es tuyo. */
  const yours = $derived(parts?.yours && !summary?.answered ? parts.yours : null);
  /** Las voces cuyo mensaje sigue en el hilo: las demás ya no llevan a ningún sitio. */
  const voices = $derived((parts?.voices ?? []).filter((v) => app.messages.some((m) => m.id === v.messageId)));
  /** Con «Te toca» y voces, la entradilla sobra: diría lo mismo dos veces. */
  const lede = $derived(parts && !(yours && voices.length) ? parts.lede : null);
  const count = $derived(app.messages.filter((m) => !m.flags.draft).length);
  /** El nombre de pila basta, salvo que dos se llamen igual. */
  const label = (v: { name: string; email: string }) => {
    const first = (name: string) => name.trim().split(/\s+/)[0] ?? name;
    return voices.filter((o) => first(o.name) === first(v.name)).length > 1 ? shortName(v) : first(v.name);
  };

  $effect(() => {
    const id = t.id;
    summary = null;
    live = '';
    error = null;
    busy = false;
    if (!can) return;
    let on = true;
    void api()
      .then((b) => b.aiSummary(id))
      .then((s) => on && (summary = s))
      .catch(() => {});
    return () => {
      on = false;
      stop?.();
      stop = null;
    };
  });

  async function summarize(refresh: boolean) {
    const id = t.id;
    busy = true;
    error = null;
    live = '';
    const r = ai.run(
      (b, token) => b.aiSummarize(id, token, refresh),
      (e) => {
        if (e.text && t.id === id) live += e.text;
      },
    );
    stop = r.stop;
    try {
      const s = await r.done;
      if (t.id === id) summary = s;
    } catch (e) {
      if (t.id === id) error = errorText(e);
    } finally {
      if (t.id === id) {
        busy = false;
        live = '';
        stop = null;
      }
    }
  }
</script>

{#if can}
  {#if busy || summary}
    <section class="sum" aria-label="Resumen de la conversación" aria-busy={busy}>
      {#if busy}
        <p class="lede"><Icon name="spark" size={17} />{live || 'Leyendo la conversación…'}</p>
      {:else if summary && parts}
        {#if yours}<p class="yours"><Icon name="spark" size={17} /><span>Te toca</span> {yours}</p>{/if}
        <div class="cols">
          <div class="main">
            {#if lede}<p class="lede" class:quiet={!!yours}>{#if !yours}<Icon name="spark" size={17} />{/if}{lede}</p>{/if}
            {#if voices.length}
              <ul class="voices">
                {#each voices as v (v.messageId)}
                  <li>
                    <button class="pc" style:--h={app.hue(v.email)} onclick={() => app.goMessage(v.messageId)} title={`Abrir el correo de ${v.name}`}>
                      <i></i><span><b>{label(v)}</b> {v.text}</span>
                    </button>
                  </li>
                {/each}
              </ul>
            {/if}
          </div>
          {#if parts.facts.length}
            <dl class="facts">
              {#each parts.facts as f (f.label + f.value)}
                <div><dt>{f.label}</dt><dd>{f.value}</dd></div>
              {/each}
            </dl>
          {/if}
        </div>
      {:else if summary}
        <p class="lede plain"><Icon name="spark" size={17} />{summary.text}</p>
      {/if}
      <div class="by">
        {#if busy}
          <button class="lnk" onclick={() => stop?.()}>Parar</button>
        {:else if summary}
          <small>
            Resumen{#if count > 1}{' '}de {summary.current ? `los ${count} mensajes` : 'la conversación'}{/if}, por {summary.model}, {relTime(summary.createdAt)}.{#if summary.answered}{' '}Has
              respondido después.{:else if !summary.current}{' '}La conversación ha cambiado desde entonces.{/if}
          </small>
          <button class="lnk" onclick={() => summarize(true)}>Volver a resumir</button>
        {/if}
      </div>
    </section>
  {:else}
    <button class="lnk start" onclick={() => summarize(false)}><Icon name="spark" size={14} /> Resumir la conversación</button>
  {/if}
  {#if error}<p class="note warn" role="alert"><Icon name="alert" /><span>{error}</span></p>{/if}
{/if}

<style>
  /* Sin hoja, sin avatar y sin cabecera: es texto de la propia página bajo el asunto, y una raya lo separa de los correos. */
  .sum {
    margin: 6px 0 16px;
    padding: 0 0 12px;
    border-bottom: 1px solid var(--line);
    container: resumen / inline-size;
  }
  .sum :global(svg) {
    display: inline-block;
    color: var(--acc);
    vertical-align: -2px;
    margin-right: 7px;
  }
  .yours {
    font: 600 18px/1.38 var(--ui);
    letter-spacing: -0.005em;
    margin: 0 0 12px;
    max-width: 46ch;
    text-wrap: balance;
    overflow-wrap: anywhere;
  }
  .yours span {
    color: var(--acc-text);
  }
  .cols {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 10px 30px;
    align-items: start;
  }
  .lede {
    font-size: 15px;
    line-height: 1.5;
    max-width: 58ch;
    overflow-wrap: anywhere;
  }
  .lede.quiet {
    font-size: inherit;
    color: var(--ink2);
  }
  .lede.plain {
    white-space: pre-wrap;
  }
  .voices {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .lede + .voices {
    margin-top: 8px;
  }
  .voices button {
    display: grid;
    grid-template-columns: 8px minmax(0, 1fr);
    gap: 10px;
    width: 100%;
    text-align: left;
    padding: 3px 8px;
    margin-left: -8px;
    border-radius: 6px;
    color: var(--ink2);
    line-height: 1.5;
  }
  .voices button:hover {
    background: var(--bg1);
    color: var(--ink);
  }
  .voices i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--pln);
    margin-top: 0.5em;
  }
  .voices b {
    font-weight: 600;
    color: var(--pfg);
  }
  .facts {
    display: grid;
    gap: 8px;
    margin: 0;
    padding: 2px 0 2px 22px;
    border-left: 1px solid var(--line);
  }
  dt {
    font-size: 12px;
    line-height: 1.3;
    color: var(--mut);
  }
  dd {
    margin: 0;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .by {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 12px;
    margin-top: 10px;
  }
  small {
    color: var(--mut);
    font-size: 12px;
  }
  .lnk {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--acc-text);
    font-size: 12.5px;
    font-weight: 500;
    padding: 2px 4px;
    margin-left: -4px;
  }
  .lnk:hover {
    text-decoration: underline;
  }
  .lnk :global(svg) {
    margin-right: 0;
  }
  .start {
    margin-bottom: 8px;
  }
  @container resumen (max-width: 520px) {
    .cols {
      grid-template-columns: minmax(0, 1fr);
    }
    .facts {
      display: flex;
      flex-wrap: wrap;
      gap: 6px 24px;
      border-left: 0;
      padding: 4px 0 0;
    }
  }
</style>
