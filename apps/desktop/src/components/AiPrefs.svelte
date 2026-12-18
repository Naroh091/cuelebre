<script lang="ts">
  // Preferencias de IA: con qué servicios, qué correo pueden leer y cuánto se lleva gastado.
  // La clave se escribe aquí una vez y va al llavero del sistema; después ya no vuelve a la pantalla.
  import { ai } from '../lib/ai.svelte';
  import { app } from '../lib/app.svelte';
  import { api, errorText, type AiEndpoint, type AiKind, type AiModelRef, type AiUsage } from '../lib/api';
  import { accountColor } from '../lib/format';
  import { ui } from '../lib/ui.svelte';
  import Icon from './Icon.svelte';

  const KINDS: Record<AiKind, { name: string; url: string; service: string; key: string }> = {
    anthropic: { name: 'Claude, de Anthropic', url: 'https://api.anthropic.com', service: 'Claude', key: 'Clave de la API de Anthropic' },
    openai: { name: 'Compatible con OpenAI', url: 'https://api.openai.com/v1', service: '', key: 'Clave de la API' },
    ollama: { name: 'Ollama, en este equipo', url: 'http://localhost:11434/v1', service: 'Ollama', key: 'Clave (normalmente no hace falta)' },
  };
  const FEATURES: Record<string, string> = {
    summary: 'Resúmenes',
    digest: 'Repaso de la bandeja',
    draft: 'Redacción',
    rewrite: 'Cambios de texto',
    replies: 'Respuestas propuestas',
    triage: 'Clasificación',
    ask: 'Asistente',
    embed: 'Búsqueda por significado',
    view: 'Views',
  };

  const C = $derived(ai.config);
  type Form = { id: string; kind: AiKind; name: string; baseUrl: string; key: string };
  let form = $state<Form | null>(null);
  let saving = $state(false);
  let formError = $state<string | null>(null);
  /** Resultado de la última prueba de cada servicio. */
  let tested = $state<Record<string, { ok: boolean; text: string }>>({});
  let testing = $state<string | null>(null);
  let usage = $state<AiUsage | null>(null);

  void api()
    .then((b) => b.aiUsage())
    .then((u) => (usage = u))
    .catch(() => {});

  const isLocal = (e: AiEndpoint | undefined) => !!e && /^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])([:/]|$)/.test(e.baseUrl);
  const endpoint = (id: string | undefined) => C?.endpoints.find((e) => e.id === id);
  /** A dónde va el correo de una cuenta con permiso, dicho para el usuario. */
  const destination = $derived.by(() => {
    const used = [...new Set([C?.capable?.endpoint, C?.fast?.endpoint, C?.embed?.endpoint].filter((x): x is string => !!x))].map(endpoint).filter((e): e is AiEndpoint => !!e);
    if (!used.length) return null;
    const outside = used.filter((e) => !isLocal(e));
    if (!outside.length) return 'El texto lo lee un modelo que funciona en este equipo: no sale de aquí.';
    return `El texto de los correos que resumas, clasifiques o consultes se envía a ${outside.map((e) => e.name).join(' y a ')}, con tu clave y bajo sus condiciones. Cuelebre no lo envía a ningún otro sitio.`;
  });

  async function change(c: Parameters<typeof ai.save>[0]) {
    const why = await ai.save(c);
    if (why) app.say(`No se ha podido guardar: ${why}`, true);
  }

  function start(kind: AiKind) {
    formError = null;
    form = { id: '', kind, name: KINDS[kind].service, baseUrl: KINDS[kind].url, key: '' };
  }
  function edit(e: AiEndpoint) {
    formError = null;
    form = { id: e.id, kind: e.kind, name: e.name, baseUrl: e.baseUrl, key: '' };
  }

  async function test(id: string, model = '') {
    testing = id;
    try {
      const probe = await (await api()).aiTestEndpoint(id, model);
      const can = probe.capabilities;
      const missing = can && !can.tools ? ' En esta prueba no ha usado herramientas: puede que el asistente y el constructor de Views no funcionen con este modelo.' : '';
      tested[id] = { ok: true, text: `Conecta.${probe.models.length ? ` Ofrece ${probe.models.length} ${probe.models.length === 1 ? 'modelo' : 'modelos'}.` : ''}${missing}` };
    } catch (e) {
      tested[id] = { ok: false, text: errorText(e) };
    } finally {
      testing = null;
      await ai.load();
    }
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    const f = form;
    if (!f || saving) return;
    saving = true;
    formError = null;
    try {
      const b = await api();
      const first = !C?.endpoints.length;
      // Una clave vacía al editar conserva la que hubiera.
      const id = await b.aiSaveEndpoint({ id: f.id, name: f.name, kind: f.kind, baseUrl: f.baseUrl, prices: endpoint(f.id)?.prices ?? [], ...(f.key || !f.id ? { key: f.key } : {}) });
      form = null;
      await ai.load();
      // Con Claude se proponen ya los modelos, para que funcione sin más pasos.
      if (first && f.kind === 'anthropic') await change({ capable: { endpoint: id, model: 'claude-opus-5-5' }, fast: { endpoint: id, model: 'claude-haiku-5-5' } });
      await test(id, f.kind === 'anthropic' ? '' : (ai.config?.capable?.endpoint === id ? ai.config.capable.model : ''));
    } catch (err) {
      formError = errorText(err);
    } finally {
      saving = false;
    }
  }

  function remove(e: AiEndpoint) {
    ui.ask(`¿Quitar «${e.name}»?`, 'Se borra su clave del llavero de este equipo. Lo que ya se haya resumido o clasificado se conserva.', 'Quitar', async () => {
      try {
        await (await api()).aiRemoveEndpoint(e.id);
      } catch (err) {
        app.say(`No se ha podido quitar: ${errorText(err)}`, true);
      }
      await ai.load();
    });
  }

  function pick(which: 'capable' | 'fast', part: Partial<AiModelRef>) {
    const now = C?.[which] ?? { endpoint: C?.endpoints[0]?.id ?? '', model: '' };
    const next = { ...now, ...part };
    // Al cambiar de servicio, el modelo anterior ya no vale.
    if (part.endpoint && part.endpoint !== now.endpoint) next.model = endpoint(part.endpoint)?.models[0] ?? '';
    void change({ [which]: next.endpoint ? next : null });
  }

  let embedTest = $state<{ ok: boolean; text: string } | 'busy' | null>(null);
  async function setEmbed(endpointId: string, model: string) {
    embedTest = null;
    await change({ embed: endpointId ? { endpoint: endpointId, model } : null });
    await ai.reindex();
  }
  async function testEmbed() {
    const chosen = C?.embed;
    if (!chosen) return;
    embedTest = 'busy';
    try {
      const size = await (await api()).aiTestEmbeddings(chosen.endpoint, chosen.model);
      embedTest = { ok: true, text: `Funciona: vectores de ${size} números.` };
    } catch (e) {
      embedTest = { ok: false, text: errorText(e) };
    }
  }
  async function setIndexed(accountId: string, on: boolean) {
    const now = C?.indexedAccounts ?? [];
    await change({ indexedAccounts: on ? [...now, accountId] : now.filter((x) => x !== accountId) });
    await ai.reindex();
  }
  /** Al cambiar las exclusiones, el índice las sigue. */
  async function exclude(c: Parameters<typeof ai.save>[0]) {
    await change(c);
    if (C?.embed) await ai.reindex();
  }

  const lines = (text: string) =>
    text
      .split('\n')
      .map((l) => l.trim())
      .filter(Boolean);
  const dollars = (micros: number) => (micros / 1_000_000).toLocaleString('es-ES', { style: 'currency', currency: 'USD', minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const count = (n: number) => n.toLocaleString('es-ES');
</script>

{#snippet model(which: 'capable' | 'fast', title: string, about: string)}
  {@const chosen = C?.[which]}
  <div class="opt wide">
    <span id={`ai-${which}`}><b>{title}</b><small>{about}</small></span>
    <span class="pair">
      {#if (C?.endpoints.length ?? 0) > 1}
        <select aria-label={`Servicio: ${title}`} value={chosen?.endpoint ?? ''} onchange={(e) => pick(which, { endpoint: e.currentTarget.value })}>
          {#each C?.endpoints ?? [] as e (e.id)}<option value={e.id}>{e.name}</option>{/each}
        </select>
      {/if}
      <input type="text" list={`ai-models-${which}`} aria-labelledby={`ai-${which}`} value={chosen?.model ?? ''} placeholder="Nombre del modelo" autocomplete="off" spellcheck="false" onchange={(e) => pick(which, { model: e.currentTarget.value.trim() })} />
      <datalist id={`ai-models-${which}`}>{#each endpoint(chosen?.endpoint ?? C?.endpoints[0]?.id)?.models ?? [] as m (m)}<option value={m}></option>{/each}</datalist>
    </span>
  </div>
{/snippet}

<h3>IA</h3>
{#if !C}
  <p class="lead">No se ha podido leer la configuración.</p>
{:else}
  <p class="lead">
    Cuelebre no trae IA propia ni servidores suyos. Si quieres resúmenes, ayuda al escribir o un asistente, conéctalo a un servicio con tu clave, o a un modelo que funcione en este equipo. Mientras no lo hagas, nada de tu correo sale de
    aquí.
  </p>

  <h4>Servicios</h4>
  {#each C.endpoints as e (e.id)}
    <div class="svc">
      <span>
        <b>{e.name}</b>
        <small>{KINDS[e.kind].name}, {e.baseUrl.replace(/^https?:\/\//, '')}. {C.withKey.includes(e.id) ? 'Clave guardada en el llavero.' : e.kind === 'ollama' ? 'Sin clave.' : 'Falta la clave.'}</small>
        {#if tested[e.id]}<small class:ok={tested[e.id]?.ok} class:bad={!tested[e.id]?.ok} role="status">{tested[e.id]?.text}</small>{/if}
      </span>
      <span class="acts">
        <button class="btn sm" disabled={testing !== null} onclick={() => test(e.id, C.capable?.endpoint === e.id ? C.capable.model : '')}><Icon name={testing === e.id ? 'sync' : 'check'} size={13} spin={testing === e.id} /> Probar</button>
        <button class="btn sm" onclick={() => edit(e)}>Cambiar</button>
        <button class="ib" onclick={() => remove(e)} aria-label={`Quitar ${e.name}`} title="Quitar"><Icon name="trash" size={15} /></button>
      </span>
    </div>
  {/each}

  {#if form}
    <form class="new" onsubmit={save} aria-label={form.id ? 'Cambiar el servicio' : 'Servicio nuevo'}>
      <label for="ai-kind">Tipo</label>
      <select
        id="ai-kind"
        value={form.kind}
        disabled={!!form.id}
        onchange={(e) => {
          const kind = e.currentTarget.value as AiKind;
          if (form) form = { ...form, kind, baseUrl: KINDS[kind].url, name: KINDS[kind].service || form.name };
        }}
      >
        {#each Object.entries(KINDS) as [k, v] (k)}<option value={k}>{v.name}</option>{/each}
      </select>
      <label for="ai-name">Nombre</label>
      <input id="ai-name" type="text" bind:value={form.name} autocomplete="off" required placeholder="Como quieras llamarlo" />
      <label for="ai-url">Dirección</label>
      <input id="ai-url" type="text" bind:value={form.baseUrl} autocomplete="off" spellcheck="false" required />
      <label for="ai-key">{KINDS[form.kind].key}</label>
      <input id="ai-key" type="password" bind:value={form.key} autocomplete="off" spellcheck="false" placeholder={form.id ? 'Déjalo vacío para conservar la guardada' : ''} />
      <p class="about">
        La clave se guarda en el llavero del sistema, no en la base de datos ni en ningún fichero de Cuelebre, y solo viaja al servicio que indicas.
        {#if form.kind === 'openai'}Sirve cualquier servicio que hable como la API de OpenAI: escribe su dirección tal como la da su documentación.{/if}
      </p>
      {#if formError}<p class="bad" role="alert">{formError}</p>{/if}
      <div class="acts">
        <button class="btn pri" disabled={saving}><Icon name={saving ? 'sync' : 'check'} size={14} spin={saving} /> {saving ? 'Guardando…' : 'Guardar y probar'}</button>
        <button type="button" class="btn" onclick={() => (form = null)} disabled={saving}>Cancelar</button>
      </div>
    </form>
  {:else}
    <div class="adds">
      {#each Object.entries(KINDS) as [k, v] (k)}<button class="btn" onclick={() => start(k as AiKind)}><Icon name="plus" size={15} />{v.name}</button>{/each}
    </div>
  {/if}

  {#if C.endpoints.length}
    <h4>Modelos</h4>
    {@render model('capable', 'Para resumir, redactar y responder preguntas', 'El más capaz que tengas. Sin él, la IA está apagada.')}
    {@render model('fast', 'Para clasificar lo que llega', 'Uno rápido y barato: se usa con cada conversación nueva. Si lo dejas vacío, se usa el de arriba.')}

    <h4>Qué correo puede leer</h4>
    {#if destination}<p class="lead">{destination}</p>{/if}
    {#each app.accounts as a, i (a.id)}
      {@const on = C.accounts.includes(a.id)}
      <div class="opt">
        <span id={`ai-acc-${i}`}><b><i class="acc-dot" style:--dot={accountColor(i)}></i> {a.email}</b><small>{on ? 'La IA puede leer el correo de esta cuenta cuando tú se lo pides.' : 'La IA no ve nada de esta cuenta.'}</small></span>
        <button class="sw" role="switch" aria-checked={on} aria-labelledby={`ai-acc-${i}`} onclick={() => change({ accounts: on ? C.accounts.filter((x) => x !== a.id) : [...C.accounts, a.id] })}><i></i></button>
      </div>
    {/each}
    <label class="fld" for="ai-senders"><b>Remitentes que nunca se envían</b><small>Una dirección o un dominio por línea: tu banco, tu médica, tu abogado.</small></label>
    <textarea id="ai-senders" rows="3" spellcheck="false" placeholder="banco.example&#10;medica@clinica.example" value={C.excludedSenders.join('\n')} onchange={(e) => exclude({ excludedSenders: lines(e.currentTarget.value) })}></textarea>
    <label class="fld" for="ai-folders"><b>Carpetas que nunca se envían</b><small>Una por línea, con el nombre que tiene en el servidor. Valen también las que cuelgan de ella.</small></label>
    <textarea id="ai-folders" rows="2" spellcheck="false" placeholder="Privado" value={C.excludedFolders.join('\n')} onchange={(e) => exclude({ excludedFolders: lines(e.currentTarget.value) })}></textarea>

    <h4>Buscar por significado</h4>
    <p class="lead">
      Encuentra correos por lo que dicen aunque no tengan las palabras que escribes: «la factura del hosting» da con un «recibo del alojamiento». Hace falta un modelo que convierta texto en vectores; Claude no tiene, pero sí Ollama (en este
      equipo, sin que nada salga de él) y la mayoría de servicios compatibles con OpenAI.
    </p>
    <div class="opt wide">
      <span id="ai-embed"><b>Modelo de vectores</b><small>Por ejemplo <code>nomic-embed-text</code> o <code>bge-m3</code> en Ollama. Si lo cambias, hay que indexar de nuevo.</small></span>
      <span class="pair">
        <select aria-label="Servicio del modelo de vectores" value={C.embed?.endpoint ?? ''} onchange={(e) => setEmbed(e.currentTarget.value, C.embed?.model ?? '')}>
          <option value="">Ninguno</option>
          {#each C.endpoints.filter((e) => e.kind !== 'anthropic') as e (e.id)}<option value={e.id}>{e.name}</option>{/each}
        </select>
        <input type="text" aria-labelledby="ai-embed" value={C.embed?.model ?? ''} disabled={!C.embed} placeholder="Nombre del modelo" autocomplete="off" spellcheck="false" onchange={(e) => setEmbed(C.embed?.endpoint ?? '', e.currentTarget.value.trim())} />
        <button class="btn sm" disabled={!C.embed?.model || embedTest === 'busy'} onclick={testEmbed}><Icon name={embedTest === 'busy' ? 'sync' : 'check'} size={13} spin={embedTest === 'busy'} /> Probar</button>
      </span>
      {#if embedTest && embedTest !== 'busy'}<small class:ok={embedTest.ok} class:bad={!embedTest.ok} role="status">{embedTest.text}</small>{/if}
    </div>
    {#if C.embed?.model}
      {@const local = isLocal(endpoint(C.embed.endpoint))}
      {#each app.accounts as a, i (a.id)}
        {@const on = C.indexedAccounts.includes(a.id)}
        {@const st = ai.index[a.id]}
        <div class="opt">
          <span id={`ai-idx-${i}`}>
            <b><i class="acc-dot" style:--dot={accountColor(i)}></i> Indexar {a.email}</b>
            <small>
              {#if !on}{local ? 'El texto se queda en este equipo.' : `Para indexarla, el texto de todos sus mensajes se envía una vez a ${ai.endpointName(C.embed.endpoint)}, y después el de cada mensaje nuevo.`}
              {:else if st?.error}<span class="bad">Se ha parado: {st.error}</span>
              {:else if st}{count(st.done)} de {count(st.total)} mensajes{st.running ? ', indexando…' : st.done >= st.total ? ', al día.' : '.'}
              {:else}Preparando…{/if}
            </small>
            {#if on && st && st.total > 0}<progress max={st.total} value={st.done} aria-label={`Indexado de ${a.email}`}></progress>{/if}
          </span>
          <button class="sw" role="switch" aria-checked={on} aria-labelledby={`ai-idx-${i}`} onclick={() => setIndexed(a.id, !on)}><i></i></button>
        </div>
      {/each}
      <p class="about">Los remitentes y carpetas que has excluido arriba tampoco se indexan. Al apagar una cuenta se borran sus vectores.</p>
    {/if}

    <h4>Correo que llega</h4>
    <div class="opt">
      <span id="ai-triage"><b>Clasificar las conversaciones nuevas</b><small>Dice de cada una si pide respuesta, es una factura, un boletín o un aviso, y qué te piden. Solo en las cuentas con permiso.</small></span>
      <button class="sw" role="switch" aria-checked={C.triage} aria-labelledby="ai-triage" onclick={() => change({ triage: !C.triage })}><i></i></button>
    </div>
    <label class="fld" for="ai-rules"><b>Normas en tus palabras</b><small>Una por línea. Lo único que pueden hacer es archivar, marcar como leído o destacar; nunca borran ni responden. Todo queda apuntado.</small></label>
    <textarea id="ai-rules" rows="3" disabled={!C.triage} placeholder="Los avisos de entrega de paquetes, márcalos como leídos" value={C.rules.join('\n')} onchange={(e) => change({ rules: lines(e.currentTarget.value) })}></textarea>

    <h4>Gasto</h4>
    <div class="opt">
      <label for="ai-limit"><b>Tope al mes, en dólares</b><small>Al llegar, la IA deja de usarse hasta el mes siguiente. Vacío: sin tope. Solo cuenta los modelos de precio conocido.</small></label>
      <input
        id="ai-limit"
        class="num"
        type="number"
        min="0"
        step="1"
        value={C.monthlyLimit ?? ''}
        placeholder="Sin tope"
        onchange={(e) => change({ monthlyLimit: e.currentTarget.value === '' ? null : Math.max(0, Number(e.currentTarget.value)) })}
      />
    </div>
    {#if usage?.rows.length}
      <table>
        <caption>Este mes llevas {dollars(usage.spentMicros)}{#if C.monthlyLimit}{' '}de {dollars(C.monthlyLimit * 1_000_000)}{/if}</caption>
        <thead><tr><th>Para qué</th><th>Modelo</th><th class="n">Peticiones</th><th class="n">Tokens</th><th class="n">Coste</th></tr></thead>
        <tbody>
          {#each usage.rows as r (r.feature + r.endpoint + r.model)}
            <tr><td>{FEATURES[r.feature] ?? r.feature}</td><td>{r.model}</td><td class="n">{count(r.requests)}</td><td class="n">{count(r.input + r.output)}</td><td class="n">{r.costMicros === null ? 'sin precio' : dollars(r.costMicros)}</td></tr>
          {/each}
        </tbody>
      </table>
    {:else if usage}
      <p class="lead">Este mes todavía no se ha usado.</p>
    {/if}
  {/if}
{/if}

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
  small.ok {
    color: var(--ok, var(--acc-text));
  }
  .bad {
    color: var(--bad);
    font-size: 12.5px;
  }
  .svc,
  .opt {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
    padding: 12px 0;
    border-bottom: 1px solid var(--line2);
  }
  .opt.wide {
    align-items: flex-start;
    flex-wrap: wrap;
    gap: 8px 24px;
  }
  .acts,
  .pair {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }
  .pair input {
    width: 190px;
  }
  select,
  input,
  textarea {
    padding: 5px 9px;
    border: 1px solid var(--line);
    border-radius: var(--r1);
    background: var(--bg2);
    color: var(--ink);
    font: inherit;
  }
  textarea {
    display: block;
    width: 100%;
    resize: vertical;
    line-height: 1.45;
  }
  textarea:disabled {
    opacity: 0.5;
  }
  input:focus,
  textarea:focus,
  select:focus {
    border-color: var(--acc);
    outline: 0;
  }
  .num {
    width: 110px;
    text-align: right;
  }
  .fld {
    display: block;
    margin: 16px 0 6px;
  }
  .adds {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 12px;
  }
  .new {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    align-items: center;
    gap: 8px 14px;
    margin-top: 12px;
    padding: 14px;
    border-radius: var(--r2);
    background: var(--bg1);
  }
  .new label {
    color: var(--ink2);
    font-size: 12.5px;
  }
  .new .about,
  .new .bad,
  .new .acts {
    grid-column: 1 / -1;
  }
  .about {
    font-size: 12.5px;
    color: var(--mut);
    max-width: 62ch;
    line-height: 1.5;
  }
  .acc-dot {
    display: inline-block;
    margin-right: 4px;
  }
  .sw:disabled {
    opacity: 0.45;
  }
  progress {
    display: block;
    width: 220px;
    height: 4px;
    margin-top: 6px;
    accent-color: var(--acc);
  }
  code {
    font-size: 12px;
  }
  .opt.wide > small {
    flex-basis: 100%;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    margin-top: 10px;
    font-size: 12.5px;
    font-variant-numeric: tabular-nums;
  }
  caption {
    text-align: left;
    font-weight: 600;
    font-size: 13.5px;
    padding-bottom: 6px;
  }
  th {
    text-align: left;
    font-weight: 500;
    color: var(--mut);
  }
  th,
  td {
    padding: 5px 0;
    border-bottom: 1px solid var(--line2);
  }
  .n {
    text-align: right;
  }
</style>
