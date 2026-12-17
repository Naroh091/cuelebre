<script lang="ts">
  // Texto de un resultado de búsqueda: lo encontrado llega entre los caracteres 2 y 3.
  // Se parte aquí y se pinta como texto, nunca como HTML: es contenido de correo.
  let { text }: { text: string } = $props();

  const parts = $derived(
    text.split('\u0002').flatMap((piece, i) => {
      if (i === 0) return [{ hit: false, text: piece }];
      const [hit = '', rest = ''] = piece.split('\u0003', 2);
      return [
        { hit: true, text: hit },
        { hit: false, text: rest },
      ];
    }),
  );
</script>

{#each parts as part, i (i)}{#if part.hit}<mark>{part.text}</mark>{:else}{part.text}{/if}{/each}

<style>
  mark {
    background: var(--acc-soft);
    color: inherit;
    border-radius: 3px;
    box-shadow: 0 0 0 1px var(--acc-soft);
  }
</style>
