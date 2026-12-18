<script lang="ts">
  // La hoja de permisos de una View: qué pide, dicho claro, y qué le deja el usuario.
  // Nada viene concedido de antemano.
  import { ai } from '../lib/ai.svelte';
  import { app } from '../lib/app.svelte';
  import type { ViewGrant } from '../lib/api';
  import { grantable, grantText, views } from '../lib/views.svelte';
  import Icon from './Icon.svelte';

  const v = $derived(views.consent);
  let chosen = $state<ViewGrant[]>([]);
  let saving = $state(false);
  $effect(() => {
    chosen = v ? [...v.granted] : [];
  });

  const endpoint = $derived(ai.config?.endpoints.find((e) => e.id === (ai.config?.fast ?? ai.config?.capable)?.endpoint));
  const local = $derived(!!endpoint && /^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])([:/]|$)/.test(endpoint.baseUrl));
  // La IA de fuera solo se pregunta si el modelo configurado es de fuera.
  const asked = $derived(v ? grantable(v.manifest).filter((g) => g !== 'ai-remote' || !local) : []);

  function toggle(g: ViewGrant) {
    chosen = chosen.includes(g) ? chosen.filter((x) => x !== g && (g !== 'ai' || x !== 'ai-remote')) : [...chosen, g, ...(g === 'ai-remote' && !chosen.includes('ai') ? (['ai'] as const) : [])];
  }

  async function save() {
    if (!v) return;
    saving = true;
    const why = await views.attempt(() => views.grant(v.id, chosen));
    saving = false;
    if (why) app.say(`No se han podido guardar los permisos: ${why}`, true);
    else views.consent = null;
  }
</script>

{#if v}
  <div class="veil" role="presentation" onclick={(e) => e.target === e.currentTarget && (views.consent = null)}>
    <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="vc-title">
      <h2 id="vc-title">Permisos de «{v.manifest.name}»</h2>
      {#if v.origin === 'imported'}
        <p class="warn"><Icon name="alert" size={15} /> Esta View viene de un fichero. Cuelebre no sabe quién la ha escrito: dale solo lo que necesite para lo que esperas de ella.</p>
      {/if}
      <p class="lead">Una View siempre puede ver tus cuentas, tus carpetas y la lista de conversaciones: quién escribe, cuándo y el asunto. No puede salir a la red, ni enviar ni borrar correo. Lo demás lo decides aquí:</p>
      {#each asked as g (g)}
        {@const t = grantText(g, endpoint?.name ?? '')}
        <div class="opt">
          <span id={`vc-${g}`}><b>{t.name}</b><small>{t.about}</small></span>
          <button class="sw" role="switch" aria-checked={chosen.includes(g)} aria-labelledby={`vc-${g}`} onclick={() => toggle(g)}><i></i></button>
        </div>
      {:else}
        <p class="lead"><b>Esta View no pide nada más.</b></p>
      {/each}
      {#if v.manifest.permissions.includes('network')}<p class="lead">Pide conectarse a {v.manifest.hosts.join(', ') || 'otros servidores'}. Las Views todavía no tienen acceso a la red, así que esa parte no funcionará.</p>{/if}
      <p class="about">Puedes cambiarlo cuando quieras desde la página de Views. Lo que haga queda en Preferencias › Agentes, en el registro.</p>
      <div class="acts">
        <button class="btn pri" disabled={saving} onclick={save}>Guardar</button>
        <button class="btn" onclick={() => (views.consent = null)}>Ahora no</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .veil {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: grid;
    place-items: center;
    background: rgb(0 0 0 / 0.32);
  }
  .sheet {
    width: min(520px, calc(100vw - 32px));
    max-height: calc(100vh - 48px);
    overflow: auto;
    padding: 22px 24px;
    border-radius: var(--r3);
    background: var(--bg2);
    box-shadow: 0 18px 50px rgb(0 0 0 / 0.3);
  }
  h2 {
    font: 600 17px var(--ui);
    margin-bottom: 10px;
  }
  .lead {
    color: var(--ink2);
    line-height: 1.5;
    margin: 8px 0;
  }
  .warn {
    display: flex;
    gap: 8px;
    padding: 9px 12px;
    border-radius: var(--r1);
    background: var(--gold-bg);
    line-height: 1.45;
  }
  .warn :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .opt {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
    padding: 12px 0;
    border-bottom: 1px solid var(--line2);
  }
  b {
    display: block;
    font-weight: 600;
  }
  small,
  .about {
    display: block;
    font-size: 12.5px;
    color: var(--mut);
    line-height: 1.45;
  }
  .about {
    margin: 12px 0;
  }
  .acts {
    display: flex;
    gap: 8px;
  }
</style>
