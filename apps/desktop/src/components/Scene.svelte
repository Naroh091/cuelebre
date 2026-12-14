<script lang="ts">
  // Resplandor que tiñe la interfaz y dibujo de la esquina de la cabecera. Solo decoración.
  import { look } from '../lib/look.svelte';
  import { momentName, sceneHTML, sceneName } from '../lib/scene';

  const html = $derived(sceneHTML(look.look.scene, 'm'));
  const label = $derived(`Escena decorativa de la cabecera: ${sceneName(look.look.scene).toLowerCase()}, ${momentName(look.moment).toLowerCase()}`);
</script>

<div class="aura" aria-hidden="true"><div class="grain"></div></div>
<!-- Marcado estático generado por lib/scene.ts; no contiene datos de correo. -->
<div class="scene" role="img" aria-label={label}>{@html html}</div>
