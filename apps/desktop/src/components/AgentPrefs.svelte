<script lang="ts">
  // Preferencias de agentes: qué programas de fuera pueden usar el correo, hasta dónde, y qué han hecho.
  // Cada uno entra con una clave que se enseña una sola vez al crearla.
  import { ACTIONS, LEVELS, OUTCOMES, agents } from '../lib/agents.svelte';
  import { app } from '../lib/app.svelte';
  import { api, errorText, type AgentClient, type AgentLevel, type AgentScope, type AgentsInfo, type AuditEntry } from '../lib/api';
  import { accountColor, ago, fullTime } from '../lib/format';
  import Icon from './Icon.svelte';

  let list = $state<AgentClient[]>([]);
  let info = $state<AgentsInfo | null>(null);
  let log = $state<AuditEntry[]>([]);
  let failed = $state<string | null>(null);
  /** Alta en curso, o el agente cuyos permisos se están cambiando. */
  let form = $state<{ id: number | null; name: string; level: AgentLevel; accounts: string[] | null } | null>(null);
  let formError = $state<string | null>(null);
  /** La clave recién creada: se enseña hasta que se cierra y no vuelve. */
  let fresh = $state<{ name: string; token: string } | null>(null);
  let copied = $state('');
  let only = $state<number | null>(null);

  async function load() {
    try {
      const b = await api();
      [list, info, log] = await Promise.all([b.agentsList(), b.agentsInfo(), b.agentsAudit(only, 100)]);
      failed = null;
    } catch (e) {
      failed = errorText(e);
    }
  }
  // Lo pendiente cambia cuando un agente pide algo: el registro también.
  $effect(() => {
    void agents.pending.length;
    void load();
  });

  const levelName = (l: AgentLevel) => LEVELS.find(([k]) => k === l)?.[1] ?? l;
  const scopeOf = (accounts: string[] | null): AgentScope => ({ accounts, folders: null, deniedFolders: [], deniedSenders: [] });
  const where = (c: AgentClient) => (c.scope.accounts ? c.scope.accounts.map((id) => app.accounts.find((a) => a.id === id)?.email ?? id).join(', ') || 'ninguna cuenta' : 'todas las cuentas');

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (!form) return;
    formError = null;
    try {
      const b = await api();
      if (form.id === null) {
        const made = await b.agentCreate(form.name, form.level, scopeOf(form.accounts));
        fresh = { name: made.client.name, token: made.token };
      } else {
        const old = list.find((c) => c.id === form?.id);
        await b.agentUpdate(form.id, form.level, { ...(old?.scope ?? scopeOf(null)), accounts: form.accounts });
      }
      form = null;
      await load();
    } catch (err) {
      formError = errorText(err);
    }
  }

  async function revoke(c: AgentClient) {
    try {
      await (await api()).agentRevoke(c.id);
      app.say(`${c.name} ya no tiene acceso.`);
      await load();
    } catch (e) {
      app.say(`No se ha podido: ${errorText(e)}`, true);
    }
  }

  function toggleAccount(id: string) {
    if (!form) return;
    const all = app.accounts.map((a) => a.id);
    const now = form.accounts ?? all;
    const next = now.includes(id) ? now.filter((x) => x !== id) : [...now, id];
    form.accounts = next.length === all.length ? null : next;
  }

  async function copy(what: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      copied = what;
      setTimeout(() => copied === what && (copied = ''), 1600);
    } catch {
      app.say('No se ha podido copiar. Selecciona el texto y cópialo a mano.', true);
    }
  }

  const claude = $derived(fresh ? `claude mcp add cuelebre --env CUELEBRE_TOKEN=${fresh.token} -- cuelebre-mcp` : '');
</script>

<h3>Agentes</h3>
<p class="lead">
  Otros programas, como Claude Code o Hermes, pueden leer y ordenar tu correo a través de Cuelebre: por el servidor MCP <code>cuelebre-mcp</code> o por la orden <code>cuelebre</code>. Cada uno entra con su clave y llega solo hasta donde le dejes. Enviar
  y borrar siempre te lo preguntan aquí.
</p>
{#if info && !info.supported}<p class="lead bad">En este sistema todavía no se puede conectar ningún agente.</p>{/if}
{#if failed}<p class="bad" role="alert">{failed}</p>{/if}

{#if agents.pending.length}
  <h4>Esperan tu confirmación</h4>
  {#each agents.pending as p (p.id)}
    <div class="row">
      <span><b>{p.summary}</b><small>{p.client}, {ago(p.at)}</small></span>
      <span class="acts">
        <button class="btn sm pri" disabled={agents.busy !== null} onclick={() => agents.resolve(p, true)}>{p.action === 'send_draft' ? 'Enviar' : 'Aprobar'}</button>
        <button class="btn sm" disabled={agents.busy !== null} onclick={() => agents.resolve(p, false)}>Rechazar</button>
      </span>
    </div>
  {/each}
{/if}

<h4>Con acceso</h4>
{#each list as c (c.id)}
  <div class="row">
    <span>
      <b>{c.name}</b>
      <small>{levelName(c.level)}, en {where(c)}. {c.lastSeen ? `Usado por última vez ${ago(c.lastSeen)}.` : 'Aún no se ha usado.'}</small>
    </span>
    <span class="acts">
      <button class="btn sm" onclick={() => ((form = { id: c.id, name: c.name, level: c.level, accounts: c.scope.accounts }), (formError = null))}>Cambiar</button>
      <button class="btn sm" onclick={() => revoke(c)}>Quitar el acceso</button>
    </span>
  </div>
{:else}
  <p class="about">Ningún programa tiene acceso a tu correo.</p>
{/each}

{#if fresh}
  <div class="key" role="group" aria-label="Clave recién creada">
    <b>Clave de {fresh.name}</b>
    <p class="about">Cópiala ahora: no se vuelve a enseñar. Quien la tenga puede hacer lo que le has permitido a este agente, así que trátala como una contraseña.</p>
    <div class="copy">
      <code>{fresh.token}</code>
      <button class="btn sm" onclick={() => fresh && copy('token', fresh.token)}><Icon name={copied === 'token' ? 'check' : 'copy'} size={13} /> {copied === 'token' ? 'Copiada' : 'Copiar'}</button>
    </div>
    <p class="about">Para Claude Code, con <code>cuelebre-mcp</code> en el <code>PATH</code>:</p>
    <div class="copy">
      <code>{claude}</code>
      <button class="btn sm" onclick={() => copy('claude', claude)}><Icon name={copied === 'claude' ? 'check' : 'copy'} size={13} /> {copied === 'claude' ? 'Copiada' : 'Copiar'}</button>
    </div>
    <p class="about">Para otros agentes y para la línea de órdenes, mira <code>docs/agentes.md</code>.</p>
    <div class="acts"><button class="btn" onclick={() => (fresh = null)}>Ya la he guardado</button></div>
  </div>
{/if}

{#if form}
  <form class="new" onsubmit={save} aria-label={form.id === null ? 'Agente nuevo' : 'Cambiar los permisos'}>
    <label for="ag-name">Nombre</label>
    <input id="ag-name" type="text" bind:value={form.name} disabled={form.id !== null} required autocomplete="off" placeholder="Para reconocerlo en el registro: Claude Code, Hermes…" />
    <span class="lbl" id="ag-level">Puede</span>
    <div class="levels" role="radiogroup" aria-labelledby="ag-level">
      {#each LEVELS as [k, name, about] (k)}
        <label class="level"><input type="radio" name="ag-level" value={k} bind:group={form.level} /><span><b>{name}</b><small>{about}</small></span></label>
      {/each}
    </div>
    {#if app.accounts.length > 1}
      <span class="lbl" id="ag-acc">En</span>
      <div class="levels" role="group" aria-labelledby="ag-acc">
        {#each app.accounts as a, i (a.id)}
          <label class="level"><input type="checkbox" checked={!form.accounts || form.accounts.includes(a.id)} onchange={() => toggleAccount(a.id)} /><span><i class="acc-dot" style:--dot={accountColor(i)}></i> {a.email}</span></label>
        {/each}
      </div>
    {/if}
    {#if formError}<p class="bad" role="alert">{formError}</p>{/if}
    <div class="acts">
      <button class="btn pri">{form.id === null ? 'Crear la clave' : 'Guardar'}</button>
      <button type="button" class="btn" onclick={() => (form = null)}>Cancelar</button>
    </div>
  </form>
{:else if !fresh}
  <div class="adds"><button class="btn" onclick={() => ((form = { id: null, name: '', level: 'drafts', accounts: null }), (formError = null))}><Icon name="plus" size={15} />Dar acceso a un agente</button></div>
{/if}

<h4>Registro</h4>
<p class="lead">Todo lo que hace cada agente, lo consiga o no. Se guarda 90 días.</p>
{#if list.length > 1}
  <select
    aria-label="De qué agente"
    value={only ?? ''}
    onchange={(e) => {
      only = e.currentTarget.value ? Number(e.currentTarget.value) : null;
      void load();
    }}
  >
    <option value="">Todos</option>
    {#each list as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
  </select>
{/if}
{#if log.length}
  <table>
    <thead><tr><th>Cuándo</th><th>Quién</th><th>Qué</th><th>Resultado</th></tr></thead>
    <tbody>
      {#each log as e (e.id)}
        <tr>
          <td title={fullTime(e.at)}>{ago(e.at)}</td>
          <td>{e.client}</td>
          <td>{ACTIONS[e.action] ?? e.action}{#if e.detail}<small>{e.detail}</small>{/if}</td>
          <td class:bad={e.outcome === 'denied' || e.outcome === 'error' || e.outcome === 'rejected'}>{OUTCOMES[e.outcome] ?? e.outcome}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{:else}
  <p class="about">Todavía no hay nada.</p>
{/if}

{#if info?.supported}<p class="about sock">Los agentes se conectan por <code>{info.socket}</code>, que solo puede abrir tu usuario.</p>{/if}

<style>
  h3 {
    font: 600 18px var(--ui);
    margin-bottom: 8px;
  }
  h4 {
    font: 600 13px var(--ui);
    color: var(--ink2);
    margin: 26px 0 2px;
  }
  .lead {
    color: var(--ink2);
    max-width: 64ch;
    line-height: 1.5;
    margin: 6px 0;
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
  .bad {
    color: var(--bad);
  }
  p.bad {
    font-size: 12.5px;
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
    padding: 12px 0;
    border-bottom: 1px solid var(--line2);
  }
  .acts {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }
  .about {
    font-size: 12.5px;
    color: var(--mut);
    max-width: 62ch;
    line-height: 1.5;
    margin: 8px 0;
  }
  .sock {
    margin-top: 22px;
  }
  code {
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  select,
  input[type='text'] {
    padding: 5px 9px;
    border: 1px solid var(--line);
    border-radius: var(--r1);
    background: var(--bg2);
    color: var(--ink);
    font: inherit;
  }
  input[type='text']:focus,
  select:focus {
    border-color: var(--acc);
    outline: 0;
  }
  input[type='radio'],
  input[type='checkbox'] {
    accent-color: var(--acc);
    margin-top: 3px;
  }
  .adds {
    margin-top: 12px;
  }
  .new,
  .key {
    margin-top: 12px;
    padding: 14px;
    border-radius: var(--r2);
    background: var(--bg1);
  }
  .new {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    align-items: start;
    gap: 12px 14px;
  }
  .new > label,
  .lbl {
    color: var(--ink2);
    font-size: 12.5px;
    padding-top: 6px;
  }
  .new .bad,
  .new .acts {
    grid-column: 1 / -1;
  }
  .levels {
    display: grid;
    gap: 8px;
    padding-top: 4px;
  }
  .level {
    display: flex;
    align-items: flex-start;
    gap: 8px;
  }
  .level b {
    font-weight: 500;
  }
  .acc-dot {
    display: inline-block;
    margin-right: 4px;
  }
  .copy {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 6px 0 12px;
  }
  .copy code {
    flex: 1;
    min-width: 0;
    padding: 7px 10px;
    border-radius: var(--r1);
    background: var(--bg2);
    box-shadow: inset 0 0 0 1px var(--line);
    user-select: all;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    margin-top: 10px;
    font-size: 12.5px;
  }
  th {
    text-align: left;
    font-weight: 500;
    color: var(--mut);
  }
  th,
  td {
    padding: 6px 12px 6px 0;
    border-bottom: 1px solid var(--line2);
    vertical-align: top;
  }
  td:first-child {
    white-space: nowrap;
    color: var(--mut);
  }
</style>
