<script lang="ts">
  // Bienvenida cuando aún no hay cuentas. Añadir una cuenta de Gmail abre el navegador del sistema;
  // no hay orden de cancelar, así que se dice con claridad.
  import { app } from '../lib/app.svelte';
  import { ui } from '../lib/ui.svelte';
  import Icon from './Icon.svelte';
</script>

<main class="welcome scroll">
  <div class="card">
    <h1>Te damos la bienvenida a Cuelebre</h1>
    <p class="lead">Todavía no hay ninguna cuenta de correo en este equipo. Añade la primera y la bandeja empezará a sincronizarse sola.</p>

    <div class="adds">
    <button class="btn pri big" onclick={() => app.addGmail()} disabled={!app.canAddGmail || app.addingAccount}>
      {#if app.addingAccount}<Icon name="sync" spin />{:else}<Icon name="plus" />{/if}
      Añadir cuenta de Gmail
    </button>
    <button class="btn big" onclick={() => (ui.addAccount = true)} disabled={app.addingAccount}><Icon name="plus" /> Añadir otra cuenta de correo</button>
    </div>

    {#if app.addingAccount}
      <p class="wait" role="status">
        <b>Termina de iniciar sesión en tu navegador…</b><br />
        Si has cerrado la pestaña, espera unos minutos o reinicia Cuelebre.
      </p>
    {:else if app.addError}
      <p class="err" role="alert"><b>No se ha podido añadir la cuenta.</b> {app.addError}<br />Puedes volver a intentarlo.</p>
    {:else if !app.canAddGmail}
      <p class="wait">
        <b>Faltan los datos de la aplicación de Google.</b><br />
        Arranca Cuelebre con <code>CUELEBRE_GOOGLE_CLIENT_ID</code> y <code>CUELEBRE_GOOGLE_CLIENT_SECRET</code> definidas; se explica en <code>docs/gmail-oauth.md</code>.
      </p>
    {/if}

    <p class="alt">Vale cualquier cuenta que se pueda leer por IMAP: la de tu proveedor, tu trabajo o tu propio dominio.</p>
  </div>
</main>

<style>
  .welcome {
    position: relative;
    z-index: 1;
    display: grid;
    place-items: center;
    padding: 24px;
    min-height: 0;
  }
  .card {
    width: min(540px, 100%);
    background: var(--bg1);
    border-radius: var(--r3);
    padding: 34px 38px 30px;
  }
  h1 {
    font: 600 27px/1.2 var(--ui);
    margin-bottom: 10px;
  }
  .lead {
    color: var(--ink2);
    font-size: 15px;
    line-height: 1.6;
    max-width: 46ch;
    margin-bottom: 22px;
  }
  .adds {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .big {
    padding: 9px 18px;
    font-size: 15px;
    border-radius: var(--r2);
  }
  .wait,
  .err {
    margin-top: 14px;
    line-height: 1.6;
    color: var(--ink2);
    max-width: 52ch;
  }
  .err {
    color: var(--bad);
  }
  .alt {
    margin-top: 24px;
    padding-top: 16px;
    border-top: 1px solid var(--line);
    color: var(--mut);
    line-height: 1.7;
  }
</style>
