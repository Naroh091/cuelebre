// Lo que los agentes de fuera han pedido y espera al usuario: enviar o borrar algo.
// Lo demás de los agentes (claves, registro) solo se mira en Preferencias y se lee allí.
import { api, errorText, type Approval, type Backend } from './api';

class AgentsState {
  /** Peticiones pendientes, la más antigua primero. */
  pending = $state<Approval[]>([]);
  /** La que se está resolviendo, para no pulsar dos veces. */
  busy = $state<number | null>(null);
  #api!: Backend;

  async start(): Promise<() => void> {
    this.#api = await api();
    const off = await this.#api.onApprovals(() => void this.load());
    await this.load();
    return off;
  }

  async load() {
    try {
      this.pending = await this.#api.approvalsPending();
    } catch {
      this.pending = [];
    }
  }

  /** Aprueba o rechaza. Devuelve el motivo si no se ha podido. */
  async resolve(a: Approval, approve: boolean): Promise<string | null> {
    this.busy = a.id;
    try {
      await this.#api.approvalResolve(a.id, approve);
      return null;
    } catch (e) {
      return errorText(e);
    } finally {
      this.busy = null;
      await this.load();
    }
  }
}

export const agents = new AgentsState();

export const LEVELS = [
  ['read', 'Solo leer', 'Buscar y leer el correo.'],
  ['drafts', 'Leer y dejar borradores', 'Además, escribir borradores que tú revisas y envías.'],
  ['reversible', 'Leer, redactar y ordenar', 'Además, archivar, mover y marcar: todo lo que se puede deshacer.'],
  ['send', 'Todo, y pedir envíos y borrados', 'Además, pedir que se envíe un borrador o se tire una conversación. Nada de eso se hace hasta que lo apruebas aquí.'],
] as const;

/** Lo que se hizo, dicho para el registro. */
export const ACTIONS: Record<string, string> = {
  list_accounts: 'Ver las cuentas',
  list_folders: 'Ver las carpetas',
  search: 'Buscar',
  list_threads: 'Listar conversaciones',
  read_thread: 'Leer una conversación',
  read_attachment: 'Leer un adjunto',
  create_draft: 'Dejar un borrador',
  send_draft: 'Enviar un borrador',
  archive: 'Archivar',
  move: 'Mover',
  mark: 'Marcar',
  trash: 'Enviar a la papelera',
};

export const OUTCOMES: Record<string, string> = {
  ok: 'Hecho',
  denied: 'Sin permiso',
  pending: 'Esperando',
  error: 'Falló',
  approved: 'Aprobado',
  rejected: 'Rechazado',
};
