<script lang="ts">
  // Añadir una cuenta que entra con contraseña. Dos pasos: la dirección, de la que salen los servidores,
  // y la contraseña. Nada se guarda hasta comprobar que se puede entrar en los dos servidores.
  import { api, errorText, type Discovery, type Security } from '../lib/api';
  import { app } from '../lib/app.svelte';
  import { ui } from '../lib/ui.svelte';
  import Icon from './Icon.svelte';

  let box = $state<HTMLFormElement>();
  let email = $state('');
  let name = $state('');
  let password = $state('');
  let found = $state<Discovery | null>(null);
  /** Los servidores se enseñan plegados cuando se conocen. */
  let showServers = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);

  const ADVICE = {
    appPassword: 'Este proveedor pide una contraseña de aplicación, distinta de la de tu cuenta. Se crea en los ajustes de seguridad de la cuenta.',
    ownLogin: 'Este proveedor suele dejar entrar solo con su propio inicio de sesión, que Cuelebre aún no tiene. Si te da una contraseña de aplicación, prueba con ella.',
    gmail: 'Es una cuenta de Gmail. Lo más cómodo es añadirla con el inicio de sesión de Google; con contraseña solo funciona si es una de aplicación.',
  };

  $effect(() => {
    void found;
    box?.querySelector<HTMLInputElement>('input:not([readonly])')?.focus();
  });

  function close() {
    if (!busy) ui.addAccount = false;
  }

  async function next(e: SubmitEvent) {
    e.preventDefault();
    if (busy) return;
    busy = true;
    error = null;
    try {
      if (!found) {
        found = await (await api()).discoverAccount(email);
        showServers = found.source === 'guess';
      } else {
        const failed = await app.addMail({ email: email.trim(), name, username: found.username, password, imap: found.imap, smtp: found.smtp });
        if (failed) error = failed;
        else ui.addAccount = false;
      }
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
    }
  }

  function back() {
    found = null;
    password = '';
    error = null;
  }

  function withGoogle() {
    ui.addAccount = false;
    void app.addGmail();
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      close();
    } else if (e.key === 'Tab') {
      // El foco no sale del diálogo.
      const all = [...(box?.querySelectorAll<HTMLElement>('input, select, button:not(:disabled), summary') ?? [])].filter((x) => x.offsetParent);
      const first = all[0];
      const last = all[all.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last?.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first?.focus();
      }
    }
  }

  const SECURITY: [Security, string][] = [
    ['tls', 'TLS'],
    ['starttls', 'STARTTLS'],
  ];
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="aa-t" tabindex="-1" onkeydown={onKey}>
   <form bind:this={box} onsubmit={next} autocomplete="off">
    <h2 id="aa-t">Añadir una cuenta de correo</h2>

    {#if !found}
      <label for="aa-email">Dirección de correo</label>
      <input id="aa-email" type="email" bind:value={email} required spellcheck="false" autocapitalize="off" placeholder="tu@dominio.es" />
      <label for="aa-name">Tu nombre <small>opcional; lo ven quienes reciben tus mensajes</small></label>
      <input id="aa-name" type="text" bind:value={name} />
      <p class="hint">Para proponerte los servidores, Cuelebre consulta el dominio de tu dirección en la base pública de Thunderbird. No envía la dirección ni la contraseña.</p>
    {:else}
      <p class="who">{email.trim()}</p>
      {#if found.advice}
        <p class="advice">{ADVICE[found.advice]}</p>
        {#if found.advice === 'gmail' && app.canAddGmail}<p><button type="button" class="btn sm" onclick={withGoogle}>Añadir con Google</button></p>{/if}
      {/if}
      <label for="aa-pass">Contraseña</label>
      <input id="aa-pass" type="password" bind:value={password} required autocomplete="off" />
      <p class="hint">Se guarda en el llavero de tu sistema, no en la base de datos de Cuelebre.</p>

      <details bind:open={showServers}>
        <summary>
          Servidores
          {#if !showServers}<span class="sum">{found.imap.host} y {found.smtp.host}</span>{/if}
        </summary>
        {#if found.source === 'guess'}
          <p class="hint">No conocemos este proveedor. Hemos puesto los nombres más habituales: compáralos con los que te dé el tuyo.</p>
        {/if}
        {#each [['Entrada (IMAP)', found.imap, 'in'], ['Salida (SMTP)', found.smtp, 'out']] as const as [title, server, id] (id)}
          <fieldset>
            <legend>{title}</legend>
            <input class="host" type="text" bind:value={server.host} required spellcheck="false" autocapitalize="off" aria-label={`Servidor de ${title}`} />
            <input class="port" type="number" min="1" max="65535" bind:value={server.port} required aria-label={`Puerto de ${title}`} />
            <select bind:value={server.security} aria-label={`Cifrado de ${title}`}>
              {#each SECURITY as [value, label] (value)}<option {value}>{label}</option>{/each}
              {#if server.security === 'none'}<option value="none">Sin cifrar</option>{/if}
            </select>
          </fieldset>
        {/each}
        <label for="aa-user">Nombre de usuario <small>casi siempre, la dirección</small></label>
        <input id="aa-user" type="text" bind:value={found.username} required spellcheck="false" autocapitalize="off" />
      </details>
    {/if}

    {#if error}<p class="err" role="alert"><b>{found ? 'No se ha podido añadir la cuenta.' : 'No se han podido buscar los servidores.'}</b> {error}</p>{/if}

    <div class="acts">
      {#if found}<button type="button" class="btn" onclick={back} disabled={busy}>Atrás</button>{/if}
      <span></span>
      <button type="button" class="btn" onclick={close} disabled={busy}>Cancelar</button>
      <button type="submit" class="btn pri" disabled={busy}>
        {#if busy}<Icon name="sync" size={14} spin />{/if}
        {found ? (busy ? 'Comprobando…' : 'Comprobar y añadir') : busy ? 'Buscando…' : 'Continuar'}
      </button>
    </div>
   </form>
  </div>
</div>

<style>
  .scrim {
    z-index: 80;
    padding-top: 9vh;
  }
  .dlg {
    width: min(500px, 92vw);
    max-height: 82vh;
    overflow: auto;
    background: var(--bg2);
    border: 1px solid var(--line);
    border-radius: var(--r3);
    box-shadow: var(--shadow2);
    padding: 20px 22px 18px;
  }
  h2 {
    font: 600 20px var(--ui);
    margin-bottom: 4px;
  }
  label {
    display: block;
    margin: 14px 0 5px;
    font-weight: 600;
  }
  small {
    font-weight: 400;
    color: var(--mut);
    margin-left: 6px;
  }
  input,
  select {
    padding: 6px 9px;
    border: 1px solid var(--line);
    border-radius: var(--r1);
    background: var(--bg2);
    color: var(--ink);
    font: inherit;
  }
  input:not(.port) {
    width: 100%;
  }
  input:focus,
  select:focus {
    outline: 0;
    border-color: var(--acc);
    box-shadow: 0 0 0 3px var(--acc-soft);
  }
  .hint,
  .advice {
    margin-top: 8px;
    font-size: 12.5px;
    line-height: 1.55;
    color: var(--mut);
    max-width: 58ch;
  }
  .advice {
    color: var(--ink2);
    font-size: 13.5px;
    padding: 9px 12px;
    border-radius: var(--r1);
    background: var(--acc-soft);
    margin-bottom: 8px;
  }
  .who {
    font-weight: 600;
    color: var(--ink2);
    overflow-wrap: anywhere;
  }
  details {
    margin-top: 16px;
    border-top: 1px solid var(--line2);
    padding-top: 12px;
  }
  summary {
    cursor: default;
    font-weight: 600;
  }
  .sum {
    font-weight: 400;
    color: var(--mut);
    margin-left: 8px;
    overflow-wrap: anywhere;
  }
  fieldset {
    border: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) 84px 118px;
    gap: 6px;
    margin-top: 12px;
  }
  legend {
    font-weight: 600;
    margin-bottom: 5px;
  }
  .port {
    width: 100%;
  }
  .err {
    margin-top: 14px;
    color: var(--bad);
    line-height: 1.55;
    overflow-wrap: anywhere;
  }
  .acts {
    display: flex;
    gap: 8px;
    margin-top: 20px;
  }
  .acts span {
    flex: 1;
  }
</style>
