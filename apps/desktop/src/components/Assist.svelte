<script lang="ts">
  // Ayuda de la IA al escribir. Lo que propone se enseña aparte y solo entra en el mensaje si el usuario lo acepta.
  import { ai } from '../lib/ai.svelte';
  import { errorText, type AiRewrite } from '../lib/api';
  import { compose, type Editing } from '../lib/compose.svelte';
  import { ui } from '../lib/ui.svelte';
  import Icon from './Icon.svelte';

  let { draft: d }: { draft: Editing } = $props();
  let instruction = $state('');
  let live = $state('');
  let result = $state<string | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let stop: (() => void) | null = null;
  let field = $state<HTMLInputElement>();

  const WAYS: [AiRewrite['how'], string][] = [
    ['shorter', 'Más corto'],
    ['formal', 'Más formal'],
    ['friendly', 'Más cercano'],
    ['fix', 'Corregir'],
  ];
  const LANGUAGES = ['inglés', 'francés', 'portugués', 'alemán', 'italiano', 'catalán', 'gallego', 'euskera', 'español'];
  /** Conversación a la que se responde, si la hay. */
  const threadId = $derived(d.mode === 'reply' || d.mode === 'replyAll' ? Number(d.threadKey?.slice(d.threadKey.lastIndexOf(':') + 1)) || null : null);

  $effect(() => {
    field?.focus();
    return () => stop?.();
  });

  async function go(call: Parameters<typeof ai.run<string>>[0]) {
    busy = true;
    error = null;
    result = null;
    live = '';
    const r = ai.run(call, (e) => {
      if (e.text) live += e.text;
    });
    stop = r.stop;
    try {
      result = (await r.done).trim();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
      stop = null;
    }
  }

  function write(e: SubmitEvent) {
    e.preventDefault();
    if (busy) return;
    const what = instruction.trim();
    if (!what && threadId === null) {
      error = 'Cuenta en pocas palabras qué quieres decir.';
      return;
    }
    void go((b, token) => b.aiDraft(d.accountId, threadId, what, token));
  }

  function rewrite(how: AiRewrite) {
    const own = compose.editor?.ownText() ?? '';
    if (!own.trim()) {
      error = 'Escribe algo primero: esto cambia lo que ya has escrito.';
      return;
    }
    void go((b, token) => b.aiRewrite(own, how, token));
  }

  function translate(e: MouseEvent) {
    ui.openMenu(
      e.currentTarget as HTMLElement,
      LANGUAGES.map((to) => ({ label: `Al ${to}`, run: () => rewrite({ how: 'translate', to }) })),
      'Traducir',
    );
  }

  function use() {
    if (result === null) return;
    compose.editor?.replaceOwn(result);
    result = null;
    instruction = '';
  }
</script>

<div class="assist" role="group" aria-label="Ayuda de la IA">
  <form onsubmit={write}>
    <Icon name="spark" size={15} />
    <input bind:this={field} bind:value={instruction} type="text" autocomplete="off" aria-label="Qué quieres decir" placeholder={threadId === null ? 'De qué va el mensaje…' : 'Qué quieres responder… (vacío: una respuesta razonable)'} disabled={busy} />
    <button class="btn sm" disabled={busy}>Escribir</button>
  </form>
  <div class="ways">
    <span>Lo que ya has escrito:</span>
    {#each WAYS as [how, name] (how)}<button class="lnk" disabled={busy} onclick={() => rewrite({ how } as AiRewrite)}>{name}</button>{/each}
    <button class="lnk" disabled={busy} aria-haspopup="menu" onclick={translate}>Traducir…</button>
  </div>
  {#if busy || result !== null}
    <div class="out" aria-live="polite" aria-busy={busy}>
      <p>{busy ? live || 'Escribiendo…' : result}</p>
      <div class="acts">
        {#if busy}
          <button class="btn sm" onclick={() => stop?.()}><Icon name="stop" size={13} /> Parar</button>
        {:else}
          <button class="btn sm pri" onclick={use}>Usar este texto</button>
          <button class="btn sm" onclick={() => (result = null)}>Descartar</button>
          <small>Sustituye lo que has escrito; la firma y el mensaje citado se quedan.</small>
        {/if}
      </div>
    </div>
  {/if}
  {#if error}<p class="bad" role="alert">{error}</p>{/if}
</div>

<style>
  .assist {
    margin: 8px 0 2px;
    padding: 8px 10px;
    border-radius: var(--r2, var(--r1));
    background: var(--bg1);
  }
  form {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--acc-text);
  }
  input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: none;
    outline: 0;
    padding: 4px 0;
    color: var(--ink);
  }
  .ways {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 12px;
    margin-top: 4px;
    font-size: 12.5px;
    color: var(--mut);
  }
  .lnk {
    color: var(--acc-text);
    font-weight: 500;
  }
  .lnk:hover:not(:disabled) {
    text-decoration: underline;
  }
  .lnk:disabled {
    opacity: 0.5;
  }
  .out {
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px solid var(--line2);
  }
  .out p {
    white-space: pre-wrap;
    line-height: 1.5;
    max-height: 220px;
    overflow: auto;
    overflow-wrap: anywhere;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-top: 8px;
  }
  small {
    color: var(--mut);
    font-size: 12px;
  }
  .bad {
    margin-top: 6px;
    color: var(--bad);
    font-size: 12.5px;
  }
</style>
