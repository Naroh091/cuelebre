// Contrato con el núcleo en Rust. Dentro de Tauri se llama a `invoke`; en un navegador normal
// (desarrollo y pruebas) se usa el backend de mentira de mock.ts.
// Fechas en segundos Unix. Los errores de las órdenes llegan como texto en español listo para mostrar.

export type Address = { name: string | null; email: string };
export type Account = { id: string; email: string; displayName: string; provider: string };
export type FolderRole =
  | 'inbox'
  | 'sent'
  | 'drafts'
  | 'trash'
  | 'junk'
  | 'archive'
  | 'all'
  | 'flagged'
  | 'important';
export type Folder = {
  id: number;
  accountId: string;
  path: string;
  name: string;
  role: FolderRole | null;
  selectable: boolean;
  total: number;
  unread: number;
};
export type Flags = { seen: boolean; flagged: boolean; answered: boolean; draft: boolean; deleted: boolean };
export type Thread = {
  id: number;
  accountId: string;
  subject: string;
  snippet: string;
  firstDate: number | null;
  lastDate: number | null;
  messageCount: number;
  unreadCount: number;
  flaggedCount: number;
  attachmentCount: number;
  participants: Address[];
};
/** `index` identifica la parte dentro del mensaje; `openable`, si se puede abrir con el programa del sistema. */
export type Attachment = { index: number; filename: string | null; contentType: string; size: number; inline: boolean; openable: boolean };
export type Message = {
  id: number;
  folderId: number;
  uid: number;
  subject: string;
  snippet: string;
  date: number | null;
  from: Address[];
  to: Address[];
  cc: Address[];
  /** A quién pidió el remitente que se responda; normalmente vacío. */
  replyTo: Address[];
  flags: Flags;
  attachments: Attachment[];
  text: string | null;
  html: string | null;
};
export type SyncState = 'syncing' | 'idle' | 'offline' | 'error';
/** Por dónde va una pasada que está trayendo mensajes. `folder` es la ruta de la carpeta, o nulo si aún no ha empezado ninguna. */
export type SyncProgress = { folder: string | null; folderNumber: number; folderCount: number; folderDone: number; folderTotal: number; added: number };
export type SyncStatus = { accountId: string; state: SyncState; message: string | null; lastSync: number | null; progress: SyncProgress | null };
export type Mark = 'seen' | 'flagged';
/** Mensaje por enviar. Solo texto plano; el remitente lo pone el núcleo (la cuenta). */
export type Draft = {
  accountId: string;
  to: Address[];
  cc: Address[];
  bcc: Address[];
  subject: string;
  text: string;
  /** `id` del mensaje al que se responde (el núcleo pone las cabeceras del hilo); nulo en mensajes nuevos y reenvíos. */
  replyToMessageId: number | null;
};
export type SendResult = { warning: string | null };
export type SyncedEvent = { accountId: string; added: number; removed: number; flagsUpdated: number };

/** Lo que ofrece un backend, sea el real o el de mentira. */
export interface Backend {
  listAccounts(): Promise<Account[]>;
  listFolders(accountId: string): Promise<Folder[]>;
  /** `folderId` nulo: todas las carpetas de la cuenta. */
  listThreads(accountId: string, folderId: number | null, limit: number, offset: number): Promise<Thread[]>;
  /** Mensajes del más antiguo al más reciente. `folderId` es la carpeta que se está mirando (nulo en «todas»). */
  getThread(threadId: number, folderId: number | null): Promise<Message[]>;
  searchThreads(accountId: string, query: string, limit: number): Promise<Thread[]>;
  setMark(accountId: string, folderId: number, uids: number[], mark: Mark, value: boolean): Promise<void>;
  /** Devuelve el identificador de la orden, para deshacerla. Un borrado definitivo sale enseguida y no tiene vuelta atrás. */
  trashMessages(accountId: string, folderId: number, uids: number[]): Promise<number>;
  moveMessages(accountId: string, folderId: number, uids: number[], destinationId: number): Promise<number>;
  /** Deshace órdenes, todas o ninguna. Devuelve los hilos recuperados, o nulo si ya habían salido hacia el servidor. */
  undoTasks(accountId: string, taskIds: number[]): Promise<number[] | null>;
  syncStatus(): Promise<SyncStatus[]>;
  /** Falso si la app arrancó sin los datos de la aplicación de Google. */
  canAddGmailAccount(): Promise<boolean>;
  /** Abre el navegador del sistema; tarda lo que el usuario tarde en Google (hasta cinco minutos). */
  addGmailAccount(): Promise<Account>;
  /** Quita la cuenta de este equipo (correo guardado y credenciales); no borra nada en el servidor. */
  removeAccount(accountId: string): Promise<void>;
  /** Rechaza con un texto en español si no se envió nada. Si resuelve con `warning`, el mensaje sí salió. */
  sendMessage(draft: Draft): Promise<SendResult>;
  /** Contenido de un adjunto. La primera vez se pide al servidor. */
  attachmentData(messageId: number, index: number): Promise<ArrayBuffer>;
  /** Guarda el adjunto en Descargas y devuelve el nombre que le ha puesto. */
  saveAttachment(messageId: number, index: number): Promise<string>;
  openAttachment(messageId: number, index: number): Promise<void>;
  onSynced(handler: (e: SyncedEvent) => void): Promise<() => void>;
  onSyncStatus(handler: (s: SyncStatus) => void): Promise<() => void>;
}

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

async function tauriBackend(): Promise<Backend> {
  const { invoke } = await import('@tauri-apps/api/core');
  const { listen } = await import('@tauri-apps/api/event');
  return {
    listAccounts: () => invoke<Account[]>('list_accounts'),
    listFolders: (accountId) => invoke<Folder[]>('list_folders', { accountId }),
    listThreads: (accountId, folderId, limit, offset) =>
      invoke<Thread[]>('list_threads', { accountId, folderId, limit, offset }),
    getThread: (threadId, folderId) => invoke<Message[]>('get_thread', { threadId, folderId }),
    searchThreads: (accountId, query, limit) => invoke<Thread[]>('search_threads', { accountId, query, limit }),
    setMark: (accountId, folderId, uids, mark, value) =>
      invoke<void>('set_mark', { accountId, folderId, uids, mark, value }),
    trashMessages: (accountId, folderId, uids) => invoke<number>('trash_messages', { accountId, folderId, uids }),
    moveMessages: (accountId, folderId, uids, destinationId) =>
      invoke<number>('move_messages', { accountId, folderId, uids, destinationId }),
    undoTasks: (accountId, taskIds) => invoke<number[] | null>('undo_tasks', { accountId, taskIds }),
    syncStatus: () => invoke<SyncStatus[]>('sync_status'),
    canAddGmailAccount: () => invoke<boolean>('can_add_gmail_account'),
    addGmailAccount: () => invoke<Account>('add_gmail_account'),
    removeAccount: (accountId) => invoke<void>('remove_account', { accountId }),
    sendMessage: (draft) => invoke<SendResult>('send_message', { draft }),
    attachmentData: (messageId, index) => invoke<ArrayBuffer>('attachment_data', { messageId, index }),
    saveAttachment: (messageId, index) => invoke<string>('save_attachment', { messageId, index }),
    openAttachment: (messageId, index) => invoke<void>('open_attachment', { messageId, index }),
    onSynced: (handler) => listen<SyncedEvent>('cuelebre://synced', (e) => handler(e.payload)),
    onSyncStatus: (handler) => listen<SyncStatus>('cuelebre://sync-status', (e) => handler(e.payload)),
  };
}

let backend: Promise<Backend> | null = null;

/** El backend se resuelve una vez; el de mentira solo se carga fuera de Tauri. */
export function api(): Promise<Backend> {
  backend ??= inTauri ? tauriBackend() : import('./mock').then((m) => m.mockBackend());
  return backend;
}

/** Texto de un error de orden: el núcleo rechaza con un string en español. */
export function errorText(e: unknown): string {
  if (typeof e === 'string') return e;
  if (e instanceof Error) return e.message;
  return 'Ha ocurrido un error inesperado.';
}
