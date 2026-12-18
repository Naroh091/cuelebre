<script lang="ts">
  // Texto de un modelo, con el formato que suele traer. Se pinta pieza a pieza, sin `{@html}`.
  import { markdown, type Inline } from '../lib/markdown';

  let { text }: { text: string } = $props();
  const blocks = $derived(markdown(text));
</script>

{#snippet run(parts: Inline[])}{#each parts as p, i (i)}{#if p.kind === 'strong'}<strong>{p.text}</strong>{:else if p.kind === 'em'}<em>{p.text}</em>{:else if p.kind === 'code'}<code>{p.text}</code>{:else}{p.text}{/if}{/each}{/snippet}

<div class="md">
  {#each blocks as b, i (i)}
    {#if b.kind === 'p'}
      <p>{@render run(b.parts)}</p>
    {:else if b.kind === 'h'}
      <p class="h">{@render run(b.parts)}</p>
    {:else if b.kind === 'pre'}
      <pre>{b.text}</pre>
    {:else if b.kind === 'ul'}
      <ul>{#each b.items as item, j (j)}<li>{@render run(item)}</li>{/each}</ul>
    {:else}
      <ol>{#each b.items as item, j (j)}<li>{@render run(item)}</li>{/each}</ol>
    {/if}
  {/each}
</div>

<style>
  .md {
    line-height: 1.5;
    color: var(--ink2);
    overflow-wrap: anywhere;
  }
  .md > * {
    margin: 0 0 8px;
  }
  .md > :last-child {
    margin-bottom: 0;
  }
  p {
    white-space: pre-line;
  }
  .h,
  strong {
    font-weight: 650;
    color: var(--ink);
  }
  ul,
  ol {
    padding-left: 1.3em;
  }
  li + li {
    margin-top: 3px;
  }
  code,
  pre {
    font-family: ui-monospace, 'SF Mono', Menlo, monospace;
    font-size: 0.9em;
    border-radius: var(--r1);
    background: var(--bg3);
  }
  code {
    padding: 1px 4px;
  }
  pre {
    padding: 8px 10px;
    overflow-x: auto;
    white-space: pre;
  }
</style>
