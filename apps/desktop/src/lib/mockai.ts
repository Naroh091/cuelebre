// IA de mentira para desarrollar y probar en el navegador. Responde con textos fijos, despacio, como si los escribiera un modelo.
// Parámetros de la dirección: `sinia` (nada configurado), `iafalla` (el servicio rechaza la clave), `ialenta` (tarda mucho), `iatope` (tope de gasto alcanzado).
import type { AiConfig, AiConfirm, AiEvent, AiIndexStatus, AiSummary, AiSummaryParts, AiTriage, Backend, Thread } from './api';

type Ai = Pick<
  Backend,
  | 'aiConfig' | 'aiSaveOptions' | 'aiSaveEndpoint' | 'aiRemoveEndpoint' | 'aiTestEndpoint' | 'aiUsage' | 'aiCancel' | 'aiSummary' | 'aiSummarize' | 'aiDigest'
  | 'searchHybrid' | 'aiIndexStatus' | 'aiIndexNow' | 'aiTestEmbeddings' | 'onIndex' | 'aiDraft' | 'aiRewrite' | 'aiQuickReplies' | 'aiTriage' | 'aiTriageNow' | 'aiAsk' | 'aiForgetChat' | 'aiConfirm' | 'onAi' | 'onAiConfirm' | 'onTriage'
>;
type World = { params: URLSearchParams; accountIds: () => string[]; subjectOf: (threadId: number) => string | null; sendersOf: (threadId: number) => { messageId: number; name: string; email: string; self: boolean }[]; firstThreads: () => { id: number; subject: string }[]; search: (accountId: string, query: string, limit: number) => Promise<Thread[]>; anyThread: (accountId: string, skip: number[]) => Thread | null };

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

const handlers = new Set<(e: AiEvent) => void>();
/** Para los demás trozos del sustituto que también hablan por el canal de la IA. */
export const emitAi = (e: AiEvent) => handlers.forEach((h) => h(e));

export function mockAi(w: World): Ai {
  const { params } = w;
  const confirmHandlers = new Set<(e: AiConfirm) => void>();
  const stopped = new Set<number>();
  const waiting = new Map<number, (allow: boolean) => void>();
  const summaries = new Map<number, AiSummary>();
  let confirmId = 0;
  let requests = 0;
  const config: AiConfig = params.has('sinia')
    ? { endpoints: [], withKey: [], fast: null, capable: null, embed: null, accounts: [], excludedFolders: [], excludedSenders: [], monthlyLimit: null, triage: false, rules: [], indexedAccounts: [] }
    : {
        endpoints: [
          { id: 'ia1', name: 'Claude', kind: 'anthropic', baseUrl: 'https://api.anthropic.com', headerNames: [], models: ['claude-opus-5-5', 'claude-haiku-5-5'], capabilities: null, prices: [] },
        ],
        withKey: ['ia1'],
        fast: { endpoint: 'ia1', model: 'claude-haiku-5-5' },
        capable: { endpoint: 'ia1', model: 'claude-opus-5-5' },
        embed: null,
        accounts: w.accountIds().slice(0, 1),
        excludedFolders: [],
        excludedSenders: [],
        monthlyLimit: 10,
        triage: true,
        rules: ['Los boletines que no he abierto en un mes, archívalos'],
        indexedAccounts: [],
      };

  /** Va soltando el texto a trozos. Falla como fallaría el servicio de verdad. */
  async function stream(token: number, text: string): Promise<string> {
    requests++;
    if (params.has('iatope')) throw 'Has llegado al tope de gasto en IA que fijaste para este mes.';
    await wait(params.has('ialenta') ? 4000 : 250);
    if (params.has('iafalla')) throw 'El servicio de IA no ha aceptado la clave. Revísala en Preferencias › IA.';
    for (const part of text.match(/\S+\s*/g) ?? []) {
      if (stopped.has(token)) throw 'Petición cancelada.';
      for (const h of handlers) h({ token, text: part });
      await wait(params.has('ialenta') ? 220 : 22);
    }
    return text;
  }
  const allowed = (accountId: string) => config.accounts.includes(accountId);

  const indexHandlers = new Set<(s: AiIndexStatus) => void>();
  const indexed = new Map<string, number>();
  const TOTAL = 240;
  const indexStatus = (accountId: string): AiIndexStatus => ({ accountId, done: indexed.get(accountId) ?? 0, total: TOTAL, running: (indexed.get(accountId) ?? 0) < TOTAL, error: null });
  /** Hace como que indexa: avanza a saltos hasta acabar. */
  function grow(accountId: string) {
    if (indexed.has(accountId)) return;
    indexed.set(accountId, 0);
    const tick = () => {
      if (!config.indexedAccounts.includes(accountId)) return void indexed.delete(accountId);
      indexed.set(accountId, Math.min(TOTAL, (indexed.get(accountId) ?? 0) + 60));
      for (const h of indexHandlers) h(indexStatus(accountId));
      if ((indexed.get(accountId) ?? 0) < TOTAL) setTimeout(tick, 400);
    };
    setTimeout(tick, 400);
  }
  if (params.has('indexado')) {
    config.embed = { endpoint: 'ia1', model: 'vectores-pequeño' };
    config.indexedAccounts = w.accountIds().slice(0, 1);
    for (const id of config.indexedAccounts) indexed.set(id, TOTAL);
  }

  return {
    async searchHybrid(accountId, query, limit) {
      const found = await w.search(accountId, query, limit);
      await wait(350);
      // Además de lo que tiene las palabras, algo que «habla de lo mismo».
      const extra = /\w+:/.test(query) ? null : w.anyThread(accountId, found.map((t) => t.id));
      return extra ? [...found, { ...extra, meaning: 'Te adjunto el recibo del alojamiento del dominio; el importe es el mismo que el año pasado.' }].slice(0, limit) : found;
    },
    async aiIndexStatus() {
      return config.embed ? config.indexedAccounts.map(indexStatus) : [];
    },
    async aiIndexNow() {
      if (config.embed) for (const id of config.indexedAccounts) grow(id);
    },
    async aiTestEmbeddings(_endpoint, model) {
      await wait(400);
      if (params.has('iafalla') || !model) throw 'El servicio no conoce ese modelo.';
      return 768;
    },
    async onIndex(handler) {
      indexHandlers.add(handler);
      return () => indexHandlers.delete(handler);
    },
    async aiConfig() {
      return structuredClone(config);
    },
    async aiSaveOptions(options) {
      Object.assign(config, JSON.parse(JSON.stringify(options)), { endpoints: config.endpoints, withKey: config.withKey });
    },
    async aiSaveEndpoint(input) {
      if (!input.name.trim()) throw 'Ponle un nombre al servicio.';
      if (!/^https:\/\/|^http:\/\/(localhost|127\.0\.0\.1)[:/]?/.test(input.baseUrl)) throw 'La dirección tiene que empezar por https://, salvo que el servicio esté en este mismo equipo.';
      const id = input.id || `ia${config.endpoints.length + 1}`;
      const found = config.endpoints.find((e) => e.id === id);
      const next = { id, name: input.name.trim(), kind: input.kind, baseUrl: input.baseUrl, headerNames: (input.headers ?? []).map(([n]) => n), models: found?.models ?? [], capabilities: found?.capabilities ?? null, prices: input.prices };
      if (found) Object.assign(found, next);
      else config.endpoints.push(next);
      if (input.key && !config.withKey.includes(id)) config.withKey.push(id);
      return id;
    },
    async aiRemoveEndpoint(id) {
      config.endpoints = config.endpoints.filter((e) => e.id !== id);
      for (const k of ['fast', 'capable', 'embed'] as const) if (config[k]?.endpoint === id) config[k] = null;
    },
    async aiTestEndpoint(id, model) {
      await wait(500);
      if (params.has('iafalla')) throw 'El servicio de IA no ha aceptado la clave. Revísala en Preferencias › IA.';
      const e = config.endpoints.find((x) => x.id === id);
      if (!e) throw 'Ese servicio ya no existe.';
      e.models = e.kind === 'anthropic' ? ['claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5'] : e.kind === 'ollama' ? ['llama3.3', 'qwen3'] : ['modelo-grande', 'modelo-pequeño'];
      e.capabilities = model ? { stream: true, tools: e.kind !== 'ollama', structured: true, embeddings: false } : e.capabilities;
      return { models: e.models, capabilities: e.capabilities };
    },
    async aiUsage() {
      const start = new Date();
      start.setDate(1);
      start.setHours(0, 0, 0, 0);
      return {
        monthStart: Math.floor(start.getTime() / 1000),
        spentMicros: 1_840_000 + requests * 21_000,
        rows: [
          { feature: 'summary', endpoint: 'ia1', model: 'claude-opus-5-5', requests: 41 + requests, input: 310_400, output: 22_100, costMicros: 1_683_600 + requests * 21_000 },
          { feature: 'triage', endpoint: 'ia1', model: 'claude-haiku-5-5', requests: 512, input: 1_204_000, output: 71_900, costMicros: 156_400 },
          { feature: 'ask', endpoint: 'ia2', model: 'llama3.3', requests: 9, input: 88_000, output: 6_300, costMicros: null },
        ],
      };
    },
    async aiCancel(token) {
      stopped.add(token);
    },
    async aiSummary(threadId) {
      return summaries.get(threadId) ?? null;
    },
    async aiSummarize(threadId, token) {
      const subject = w.subjectOf(threadId) ?? 'esta conversación';
      const senders = w.sendersOf(threadId);
      const others = senders.filter((s) => !s.self);
      // Como la aplicación: lo que dice cada uno solo donde hablan varios.
      const many = senders.length >= 3 && new Set(others.map((s) => s.email)).size >= 2;
      const says = ['propone cerrar el asunto esta semana.', 'está de acuerdo, con una condición sobre los plazos.', 'pide tu confirmación antes del jueves.'];
      const seen = new Set<string>();
      const voices = many
        ? others.filter((s) => !seen.has(s.email) && seen.add(s.email)).slice(0, 3).map((s, i) => ({ messageId: s.messageId, name: s.name, email: s.email, text: says[i] ?? says[0]! }))
        : [];
      if (stopped.has(token)) throw new Error('Cancelado.');
      await wait(500);
      const parts: AiSummaryParts = {
        lede: `Se habla de «${subject}». Quien escribe propone cerrar el asunto esta semana y pide confirmación.`,
        yours: others.length ? 'responder antes del jueves y adjuntar el documento que falta.' : null,
        voices,
        facts: others.length ? [{ label: 'Tu plazo', value: 'jueves' }] : [],
      };
      const text = parts.yours ? `${parts.lede}\nPendiente: ${parts.yours}` : parts.lede;
      const summary: AiSummary = { text, parts, model: 'claude-opus-5-5', createdAt: Math.floor(Date.now() / 1000), current: true, answered: false };
      summaries.set(threadId, summary);
      return summary;
    },
    async aiDigest(accountIds, token) {
      if (!accountIds.some(allowed)) throw 'No hay correo en la bandeja que se pueda enviar a la IA. Revisa los permisos por cuenta en Preferencias › IA.';
      const [a, b] = w.firstThreads();
      return stream(
        token,
        `Dos cosas piden respuesta hoy: «${a?.subject ?? 'un mensaje'}» [hilo ${a?.id ?? 1}] y «${b?.subject ?? 'otro mensaje'}» [hilo ${b?.id ?? 2}].\n\nEl resto son avisos y boletines que pueden esperar.`,
      );
    },
    async aiDraft(_accountId, threadId, instruction, token) {
      const about = instruction.trim() || 'lo que comentas';
      return stream(token, threadId === null ? `Hola:\n\nTe escribo por ${about}. ¿Te viene bien que lo veamos esta semana?\n\nUn saludo` : `Hola:\n\nGracias por el mensaje. Sobre ${about}: de acuerdo, me parece bien.\n\nUn saludo`);
    },
    async aiRewrite(content, how, token) {
      const first = content.trim().split('\n')[0] ?? '';
      const out = how.how === 'shorter' ? first : how.how === 'translate' ? `[${how.to}] ${content.trim()}` : how.how === 'formal' ? `Estimado equipo:\n\n${content.trim()}\n\nAtentamente` : how.how === 'friendly' ? `¡Hola!\n\n${content.trim()}\n\n¡Un abrazo!` : content.trim();
      return stream(token, out);
    },
    async aiQuickReplies() {
      await wait(400);
      if (params.has('iafalla')) throw 'El servicio de IA no ha aceptado la clave. Revísala en Preferencias › IA.';
      return ['De acuerdo, gracias.', 'Lo miro y te digo algo mañana.', 'Ahora mismo no puedo; ¿lo vemos la semana que viene?'];
    },
    async aiTriage(threadIds) {
      if (!config.triage) return [];
      const kinds: AiTriage['category'][] = ['needs_reply', 'informative', 'newsletter', 'notification', 'invoice'];
      return threadIds
        .filter((id) => id % 3 !== 0)
        .map((threadId) => {
          const category = kinds[threadId % kinds.length] ?? 'informative';
          return {
            threadId,
            category,
            priority: category === 'needs_reply' ? 3 : 1,
            gist: category === 'needs_reply' ? 'Espera tu confirmación antes del jueves.' : category === 'invoice' ? 'Factura de marzo, 48,40 €.' : 'Nada que hacer.',
            tasks: category === 'needs_reply' ? ['Confirmar la fecha'] : [],
            due: category === 'needs_reply' ? '2026-03-05' : null,
            facts: category === 'invoice' ? [{ label: 'Importe', value: '48,40 €' }] : [],
          };
        });
    },
    async aiTriageNow() {
      await wait(600);
      return 4;
    },
    async aiAsk(_chat, question, accountIds, token) {
      if (!accountIds.some(allowed)) throw 'No has dado permiso para usar la IA con ninguna de estas cuentas. Puedes hacerlo en Preferencias › IA.';
      const [a] = w.firstThreads();
      const step = async (tool: string, label: string) => {
        for (const h of handlers) h({ token, tool, label, done: false });
        await wait(params.has('ialenta') ? 2000 : 350);
        if (stopped.has(token)) throw 'Petición cancelada.';
        for (const h of handlers) h({ token, tool, done: true });
      };
      await step('search', `Buscando «${question.slice(0, 40)}»`);
      await step('read_thread', 'Leyendo una conversación');
      if (/borrador|responde|contesta/i.test(question)) {
        const id = ++confirmId;
        const allow = await new Promise<boolean>((resolve) => {
          waiting.set(id, resolve);
          for (const h of confirmHandlers) h({ id, token, tool: 'create_draft', summary: 'Dejar un borrador de respuesta', detail: 'Re: Plazos\n\nDe acuerdo con la fecha. Gracias.' });
        });
        return { text: await stream(token, allow ? 'Te he dejado el borrador en Borradores. Revísalo antes de enviarlo.' : 'De acuerdo, no he guardado nada.'), cut: false };
      }
      return { text: await stream(token, `Según lo que he leído, quedasteis en verlo esta semana [hilo ${a?.id ?? 1}]. No encuentro nada más reciente sobre eso.`), cut: false };
    },
    async aiForgetChat() {},
    async aiConfirm(id, allow) {
      waiting.get(id)?.(allow);
      waiting.delete(id);
    },
    async onAi(handler) {
      handlers.add(handler);
      return () => handlers.delete(handler);
    },
    async onAiConfirm(handler) {
      confirmHandlers.add(handler);
      return () => confirmHandlers.delete(handler);
    },
    async onTriage() {
      return () => {};
    },
  };
}
