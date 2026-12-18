<script lang="ts">
  // Preferencias. Cada cambio se aplica y se guarda al momento; no hay botón de aceptar.
  import { app } from '../lib/app.svelte';
  import { api, errorText, type SystemChange, type SystemState } from '../lib/api';
  import { accountColor } from '../lib/format';
  import { look } from '../lib/look.svelte';
  import { UNDO_SEND, settings, type Settings } from '../lib/settings.svelte';
  import { KEYS, SHORTCUTS } from '../lib/shortcuts';
  import { ui } from '../lib/ui.svelte';
  import AgentPrefs from './AgentPrefs.svelte';
  import AiPrefs from './AiPrefs.svelte';
  import Icon from './Icon.svelte';
  import RichText from './RichText.svelte';

  const SECTIONS = [
    ['general', 'General', 'sliders'],
    ['write', 'Redacción', 'draft'],
    ['accounts', 'Cuentas', 'user'],
    ['ai', 'IA', 'spark'],
    ['agents', 'Agentes', 'plug'],
    ['privacy', 'Privacidad', 'shield'],
    ['keys', 'Atajos', 'keyboard'],
  ] as const;

  let box = $state<HTMLDivElement>();
  let picked = $state<string | null>(null);
  const S = $derived(settings.values);
  const account = $derived(app.account(picked ?? '') ?? app.accounts[0] ?? null);
  const back = document.activeElement instanceof HTMLElement ? document.activeElement : null;

  // Nombre y firma se guardan al hacer una pausa y al cerrar.
  let timer: ReturnType<typeof setTimeout> | undefined;
  let pending: { id: string; name: string; signature: string } | null = null;
  function saveNow() {
    clearTimeout(timer);
    if (pending) void app.setIdentity(pending.id, pending.name, pending.signature);
    pending = null;
  }
  function saveLater(id: string, change: { name?: string; signature?: string }) {
    const a = app.account(id);
    if (!a) return;
    if (pending && pending.id !== id) saveNow();
    pending = { id, name: a.displayName, signature: a.signature, ...pending, ...change };
    clearTimeout(timer);
    timer = setTimeout(saveNow, 500);
  }

  $effect(() => {
    box?.querySelector<HTMLElement>('[aria-current="page"]')?.focus();
    return saveNow;
  });

  let system = $state<SystemState | null>(null);
  const readSystem = async () => (system = await (await api()).systemState());
  void readSystem().catch(() => {});
  async function change(c: SystemChange) {
    try {
      await (await api()).changeSystem(c);
      await readSystem();
      if (c === 'defaultMail') app.say('Pedido al sistema. Si pregunta, elige Cuelebre.');
    } catch (e) {
      app.say(`No se ha podido cambiar: ${errorText(e)}.`, true);
    }
  }

  async function set<K extends keyof Settings>(key: K, value: Settings[K]) {
    const why = await settings.set(key, value);
    if (why) app.say(`No se ha podido guardar el ajuste: ${why}`, true);
  }
  function close() {
    ui.prefs = null;
    back?.focus();
  }
  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      close();
    } else if (e.key === 'Tab') {
      const all = [...(box?.querySelectorAll<HTMLElement>('button:not([tabindex="-1"]):not(:disabled), input:not([hidden]):not(:disabled), select:not(:disabled), textarea:not(:disabled), [contenteditable="true"]') ?? [])];
      const at = all.indexOf(document.activeElement as HTMLElement);
      const edge = e.shiftKey ? 0 : all.length - 1;
      if (at === edge || at === -1) {
        e.preventDefault();
        all[e.shiftKey ? all.length - 1 : 0]?.focus();
      }
    }
  }
</script>

{#snippet toggle(key: 'signReplies' | 'remoteImages' | 'markRead' | 'notifications' | 'notificationSound' | 'notificationContent' | 'background', title: string, about: string, off = false)}
  <div class="opt">
    <span id={`pf-${key}`}><b>{title}</b><small>{about}</small></span>
    <button class="sw" role="switch" aria-checked={S[key]} aria-labelledby={`pf-${key}`} disabled={off} onclick={() => set(key, !S[key])}><i></i></button>
  </div>
{/snippet}

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="prefs" role="dialog" aria-modal="true" aria-label="Preferencias" tabindex="-1" bind:this={box} onkeydown={onKey}>
    <nav aria-label="Apartados">
      <h2>Preferencias</h2>
      {#each SECTIONS as [k, name, icon] (k)}
        <button aria-current={ui.prefs === k ? 'page' : undefined} onclick={() => (ui.prefs = k)}><Icon name={icon} size={16} />{name}</button>
      {/each}
      <button
        onclick={() => {
          close();
          look.panelOpen = true;
        }}><Icon name="brush" size={16} />Apariencia</button
      >
    </nav>
    <div class="pane scroll">
      <button class="ib close" onclick={close} aria-label="Cerrar las preferencias"><Icon name="x" /></button>
      {#if ui.prefs === 'general'}
        <h3>General</h3>
        {@render toggle('markRead', 'Dar por leída una conversación al abrirla', 'Si lo apagas, se marca a mano con su atajo o desde el menú.')}
        {@render toggle('notifications', 'Avisar del correo nuevo', 'Solo de lo que entra en la bandeja de entrada, y no si ya estás mirando Cuelebre.')}
        {@render toggle('notificationContent', 'Enseñar quién escribe y qué dice', 'Apágalo si otras personas ven tu pantalla.', !S.notifications)}
        {@render toggle('notificationSound', 'Con sonido', 'El que tenga el sistema para los avisos.', !S.notifications)}
        {@render toggle('background', 'Seguir recibiendo correo al cerrar la ventana', 'Cuelebre se queda en el icono junto al reloj. Para cerrarlo del todo, elige Salir.')}
        <div class="opt">
          <span id="pf-auto"><b>Abrir al iniciar sesión</b><small>Arranca sin enseñar la ventana.</small></span>
          <button class="sw" role="switch" aria-checked={system?.autostart ?? false} aria-labelledby="pf-auto" disabled={!system?.installed} onclick={() => change({ autostart: !system?.autostart })}><i></i></button>
        </div>
        <div class="opt">
          <span><b>Programa de correo del sistema</b><small>Para que los enlaces de correo de otros programas abran Cuelebre.</small></span>
          <button class="btn sm" disabled={!system?.installed} onclick={() => change('defaultMail')}>Usar Cuelebre</button>
        </div>
        {#if system && !system.installed}<p class="dev">Esta copia se ejecuta sin instalar: el sistema no enseña sus avisos, no la abre al iniciar sesión ni le pasa los enlaces.</p>{/if}
      {:else if ui.prefs === 'write'}
        <h3>Redacción</h3>
        <div class="opt">
          <label for="pf-undo"><b>Deshacer el envío</b><small>Tiempo que espera cada mensaje antes de salir.</small></label>
          <select id="pf-undo" value={S.undoSend} onchange={(e) => set('undoSend', Number(e.currentTarget.value))}>
            {#each UNDO_SEND as s (s)}<option value={s}>{s ? `${s} segundos` : 'Enviar al momento'}</option>{/each}
          </select>
        </div>
        {@render toggle('signReplies', 'Firmar también las respuestas', 'La firma de la cuenta se pone encima del mensaje citado.')}
      {:else if ui.prefs === 'accounts'}
        <h3>Cuentas</h3>
        {#if app.accounts.length > 1}
          <div class="tabs2" role="group" aria-label="Cuenta">
            {#each app.accounts as a, i (a.id)}
              <button aria-pressed={a.id === account?.id} onclick={() => (picked = a.id)}><i class="acc-dot" style:--dot={accountColor(i)}></i>{a.email}</button>
            {/each}
          </div>
        {/if}
        {#if account}
          {#key account.id}
            {@const id = account.id}
            {#if app.accounts.length === 1}<p class="mail">{account.email}</p>{/if}
            <label class="fld" for="pf-name"><b>Tu nombre</b><small>El que ven quienes reciben tus mensajes.</small></label>
            <input id="pf-name" type="text" value={account.displayName} autocomplete="off" oninput={(e) => saveLater(id, { name: e.currentTarget.value })} />
            <p class="fld"><b>Firma</b><small>Se pone al final de cada mensaje nuevo.</small></p>
            <div class="sign"><RichText html={account.signature} label="Firma" placeholder="Sin firma" onchange={(b) => saveLater(id, { signature: b.empty ? '' : b.html })} /></div>
            <button class="btn sm quit" onclick={() => app.askRemoveAccount(id)}>Quitar esta cuenta del equipo</button>
          {/key}
        {/if}
        <div class="adds">
          {#if app.canAddGmail}
            <button class="btn" onclick={() => app.addGmail()} disabled={app.addingAccount}><Icon name={app.addingAccount ? 'sync' : 'plus'} spin={app.addingAccount} size={15} />{app.addingAccount ? 'Esperando a Google…' : 'Añadir una cuenta de Gmail'}</button>
          {/if}
          <button class="btn" onclick={() => (ui.addAccount = true)} disabled={app.addingAccount}><Icon name="plus" size={15} />Añadir otra cuenta de correo</button>
        </div>
      {:else if ui.prefs === 'ai'}
        <AiPrefs />
      {:else if ui.prefs === 'agents'}
        <AgentPrefs />
      {:else if ui.prefs === 'privacy'}
        <h3>Privacidad</h3>
        {@render toggle('remoteImages', 'Cargar siempre las imágenes de internet', 'Al cargarlas, quien envía el mensaje puede saber que lo has abierto, cuándo y desde dónde.')}
      {:else}
        <h3>Atajos</h3>
        <dl>
          {#each SHORTCUTS as [what, ...keys] (what)}<dt>{what}</dt><dd>{#each keys as k (k)}<kbd>{k}</kbd>{' '}{/each}</dd>{/each}
          <dt>Eliminar la conversación</dt>
          <dd><kbd>{KEYS.trash}</kbd></dd>
        </dl>
      {/if}
    </div>
  </div>
</div>

<style>
  .prefs {
    display: grid;
    grid-template-columns: 196px minmax(0, 1fr);
    width: min(780px, 94vw);
    height: min(580px, 84vh);
    background: var(--bg2);
    border: 1px solid var(--line);
    border-radius: var(--r3);
    box-shadow: var(--shadow2);
    overflow: hidden;
    outline: 0;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 18px 10px;
    background: var(--bg1);
    border-right: 1px solid var(--line2);
  }
  nav h2 {
    font: 600 18px var(--ui);
    padding: 0 8px 10px;
  }
  nav button {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 6px 8px;
    text-align: left;
    color: var(--ink2);
  }
  nav button:hover {
    background: var(--bg3);
  }
  nav button[aria-current] {
    background: var(--acc-soft);
    color: var(--acc-text);
    font-weight: 600;
  }
  .pane {
    position: relative;
    padding: 18px 24px 24px;
  }
  .close {
    position: absolute;
    top: 12px;
    right: 12px;
  }
  h3 {
    font: 600 18px var(--ui);
    margin-bottom: 8px;
  }
  .opt {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
    padding: 12px 0;
    border-bottom: 1px solid var(--line2);
  }
  b {
    display: block;
    font-weight: 600;
  }
  small {
    display: block;
    font-size: 12.5px;
    color: var(--mut);
    max-width: 58ch;
  }
  select,
  input {
    padding: 5px 9px;
    border: 1px solid var(--line);
    border-radius: var(--r1);
    background: var(--bg2);
  }
  input {
    width: 100%;
  }
  .sw:disabled {
    opacity: 0.45;
  }
  .dev {
    margin-top: 14px;
    font-size: 12.5px;
    color: var(--mut);
    max-width: 62ch;
  }
  .mail {
    color: var(--ink2);
  }
  .fld {
    display: block;
    margin: 16px 0 6px;
  }
  .sign {
    display: flex;
    min-height: 130px;
    padding: 0 12px;
    border: 1px solid var(--line);
    border-radius: var(--r1);
  }
  .sign:focus-within,
  input:focus {
    border-color: var(--acc);
    outline: 0;
  }
  .tabs2 {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .tabs2 button {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 4px 10px;
    color: var(--ink2);
  }
  .tabs2 button:hover {
    background: var(--bg3);
  }
  .tabs2 button[aria-pressed='true'] {
    background: var(--acc-soft);
    color: var(--acc-text);
    font-weight: 600;
  }
  .quit {
    margin-top: 14px;
    color: var(--bad);
  }
  .adds {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 22px;
  }
  dl {
    display: grid;
    grid-template-columns: 1fr auto;
    margin: 0;
  }
  dt,
  dd {
    margin: 0;
    padding: 7px 0;
    border-bottom: 1px solid var(--line2);
  }
</style>
