// Agentes de mentira para el navegador: `?agentes` trae uno dado de alta, su registro y una petición pendiente.
import type { AgentClient, Approval, AuditEntry, Backend } from './api';

type Part = Pick<Backend, 'agentsInfo' | 'agentsList' | 'agentCreate' | 'agentUpdate' | 'agentRevoke' | 'agentsAudit' | 'approvalsPending' | 'approvalResolve' | 'onApprovals'>;

export function mockAgents(say: (text: string) => void): Part {
  const params = new URLSearchParams(location.search);
  const now = () => Math.floor(Date.now() / 1000);
  let nextId = 1;
  const clients: AgentClient[] = [];
  const log: AuditEntry[] = [];
  let pending: Approval[] = [];
  const handlers = new Set<() => void>();
  const note = (client: AgentClient | { id: null; name: string }, action: string, detail: string, outcome: string, at = now()) => log.unshift({ id: nextId++, at, clientId: client.id, client: client.name, action, detail, outcome });

  if (params.has('agentes')) {
    const hermes: AgentClient = { id: nextId++, name: 'Hermes', kind: 'agent', level: 'send', scope: { accounts: null, folders: null, deniedFolders: [], deniedSenders: [] }, createdAt: now() - 86400 * 3, lastSeen: now() - 120, revoked: false };
    clients.push(hermes);
    note(hermes, 'search', '«plazos imprenta»', 'ok', now() - 400);
    note(hermes, 'read_thread', 'hilo 3: Fecha de lanzamiento', 'ok', now() - 380);
    note(hermes, 'create_draft', 'para bea@cuelebre.test: Re: Fecha de lanzamiento', 'ok', now() - 300);
    note(hermes, 'send_draft', 'Enviar a bea@cuelebre.test: «Re: Fecha de lanzamiento»', 'pending', now() - 120);
    pending.push({
      id: nextId++,
      at: now() - 120,
      clientId: hermes.id,
      client: hermes.name,
      action: 'send_draft',
      summary: 'Enviar a bea@cuelebre.test: «Re: Fecha de lanzamiento»',
      payload: { draft: 1, text: 'Hola, Bea:\n\nPor mi parte el 21 encaja. Confirmo con la imprenta mañana y te digo.\n\nUn abrazo,\nAna' },
      state: 'pending',
    });
  }

  return {
    async agentsInfo() {
      return { socket: '/Users/ana/Library/Application Support/app.cuelebre.desktop/cuelebre.sock', supported: true };
    },
    async agentsList() {
      return clients.filter((c) => !c.revoked).map((c) => ({ ...c }));
    },
    async agentCreate(name, level, scope) {
      if (!name.trim()) throw 'ponle un nombre para reconocerlo en el registro';
      const client: AgentClient = { id: nextId++, name: name.trim(), kind: 'agent', level, scope, createdAt: now(), lastSeen: null, revoked: false };
      clients.push(client);
      return { client: { ...client }, token: `cue_${Array.from({ length: 40 }, (_, i) => 'abcdefghjkmnpqrstuvwxyz23456789'[(i * 7 + client.id * 13) % 31]).join('')}` };
    },
    async agentUpdate(id, level, scope) {
      const c = clients.find((x) => x.id === id);
      if (c) Object.assign(c, { level, scope });
    },
    async agentRevoke(id) {
      const c = clients.find((x) => x.id === id);
      if (c) c.revoked = true;
      pending = pending.filter((p) => p.clientId !== id);
      for (const h of handlers) h();
    },
    async agentsAudit(clientId, limit) {
      return log.filter((e) => clientId === null || e.clientId === clientId).slice(0, limit);
    },
    async approvalsPending() {
      return pending.map((p) => ({ ...p }));
    },
    async approvalResolve(id, approve) {
      const p = pending.find((x) => x.id === id);
      if (!p) return;
      pending = pending.filter((x) => x.id !== id);
      note({ id: p.clientId, name: p.client } as AgentClient, p.action, p.summary, approve ? 'approved' : 'rejected');
      if (approve && p.action === 'send_draft') say('Enviado.');
      for (const h of handlers) h();
    },
    async onApprovals(handler) {
      handlers.add(handler);
      return () => handlers.delete(handler);
    },
  };
}
