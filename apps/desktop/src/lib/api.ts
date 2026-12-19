// Contrato con el núcleo en Rust. Dentro de Tauri se llama a `invoke`; en un navegador normal
// (desarrollo y pruebas) se usa el backend de mentira de mock.ts.
// Fechas en segundos Unix. Los errores de las órdenes llegan como texto en español listo para mostrar.

export type Address = { name: string | null; email: string };
export type Account = { id: string; email: string; displayName: string; provider: string; /** En HTML; vacía si no hay. */ signature: string };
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
  /** En una búsqueda: el asunto y un trozo del texto con lo encontrado entre los caracteres 2 y 3. */
  markedSubject?: string;
  excerpt?: string;
  /** Encontrada por lo que dice y no solo por sus palabras: el pasaje que más se parece a lo buscado. */
  meaning?: string;
};
/**
 * `index` identifica la parte dentro del mensaje; `inline`, si la enseña el propio texto, que la llama `cid:` más `contentId`;
 * `openable`, si se puede abrir con el programa del sistema.
 */
export type Attachment = { index: number; filename: string | null; contentType: string; size: number; inline: boolean; contentId: string | null; openable: boolean };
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
  /** Borrador de este equipo del que el mensaje es una copia, si lo hay. */
  draftId: number | null;
  attachments: Attachment[];
  text: string | null;
  html: string | null;
};
export type SyncState = 'syncing' | 'idle' | 'offline' | 'error';
/** Por dónde va una pasada que está trayendo mensajes. `folder` es la ruta de la carpeta, o nulo si aún no ha empezado ninguna. */
export type SyncProgress = { folder: string | null; folderNumber: number; folderCount: number; folderDone: number; folderTotal: number; added: number };
export type SyncStatus = { accountId: string; state: SyncState; message: string | null; lastSync: number | null; progress: SyncProgress | null };
export type Mark = 'seen' | 'flagged';
export type DraftMode = 'new' | 'reply' | 'replyAll' | 'forward';
/** Lo escrito en el redactor, con formato y en texto plano. El remitente lo pone el núcleo (la cuenta). */
export type DraftInput = {
  accountId: string;
  mode: DraftMode;
  to: Address[];
  cc: Address[];
  bcc: Address[];
  subject: string;
  text: string;
  html: string | null;
  /** `id` del mensaje al que se responde (el núcleo pone las cabeceras del hilo); nulo en mensajes nuevos y reenvíos. */
  replyToMessageId: number | null;
};
export type DraftFile = { id: number; filename: string; contentType: string; size: number; /** Si es una imagen del texto, cómo la llama. */ contentId: string | null };
/** Un borrador guardado. `foreign`: se escribió en otro programa y puede traer formato que aquí se pierda. */
export type SavedDraft = Omit<DraftInput, 'replyToMessageId'> & { id: number; files: DraftFile[]; updatedAt: number; foreign: boolean };
/** Cómo acabó un envío. Con `error` no se ha enviado nada y el mensaje sigue en Borradores; con `warning`, sí salió. */
export type SentEvent = { draftId: number; accountId: string; error: string | null; warning: string | null };
export type SyncedEvent = { accountId: string; added: number; removed: number; flagsUpdated: number };

export type Security = 'tls' | 'starttls' | 'none';
export type Server = { host: string; port: number; security: Security };
/**
 * Servidores propuestos para una dirección. `source`: proveedor conocido, base pública de Thunderbird o nombres supuestos.
 * `advice`: lo que conviene decir sobre el proveedor.
 */
export type Discovery = { imap: Server; smtp: Server; username: string; source: 'known' | 'directory' | 'guess'; advice: 'appPassword' | 'ownLogin' | 'gmail' | null };
export type NewMailAccount = { email: string; name: string; username: string; password: string; imap: Server; smtp: Server };

/** El servidor de una cuenta ha traído resultados (`added`) o ha terminado de buscar (`done`). */
export type FoundEvent = { token: number; accountId: string; added: number; done: boolean; error: string | null };

/** Algo pedido desde fuera de la ventana: un enlace de correo, un aviso, el icono del sistema. */
export type AppRequest =
  | { kind: 'compose'; to: Address[]; cc: Address[]; bcc: Address[]; subject: string; text: string }
  | { kind: 'thread'; accountId: string; folderId: number; threadId: number };
/** `installed`: falso si se ejecuta sin instalar, y entonces el sistema no puede arrancarlo ni darle enlaces. */
export type SystemState = { autostart: boolean; installed: boolean };
export type SystemChange = { autostart: boolean } | 'defaultMail';

// ---------- IA con las claves del usuario ----------
export type AiKind = 'anthropic' | 'openai' | 'ollama';
export type AiCapabilities = { stream: boolean; tools: boolean; structured: boolean; embeddings: boolean };
/** Dólares por millón de tokens. */
export type AiPrice = { model: string; input: number; output: number };
/** Un servicio de IA. Su clave no sale nunca del llavero: `headerNames` solo dice qué cabeceras de más lleva. */
export type AiEndpoint = { id: string; name: string; kind: AiKind; baseUrl: string; headerNames: string[]; models: string[]; capabilities: AiCapabilities | null; prices: AiPrice[] };
export type AiModelRef = { endpoint: string; model: string };
export type AiOptions = {
  /** Modelo para lo rápido y frecuente (clasificar) y para lo que pide más (resumir, redactar, preguntar). */
  fast: AiModelRef | null;
  capable: AiModelRef | null;
  embed: AiModelRef | null;
  /** Cuentas cuyo correo se puede enviar a la IA. */
  accounts: string[];
  excludedFolders: string[];
  excludedSenders: string[];
  /** Tope de gasto al mes, en dólares. */
  monthlyLimit: number | null;
  triage: boolean;
  rules: string[];
  indexedAccounts: string[];
};
export type AiConfig = AiOptions & { endpoints: AiEndpoint[]; /** Servicios con clave guardada. */ withKey: string[] };
/** `key` y `headers` sin indicar conservan lo que hubiera. */
export type AiEndpointInput = { id: string; name: string; kind: AiKind; baseUrl: string; key?: string; headers?: [string, string][]; prices: AiPrice[] };
export type AiProbe = { models: string[]; capabilities: AiCapabilities | null };
export type AiUsageRow = { feature: string; endpoint: string; model: string; requests: number; input: number; output: number; /** Millonésimas de dólar; nulo si no se sabe el precio. */ costMicros: number | null };
export type AiUsage = { monthStart: number; rows: AiUsageRow[]; spentMicros: number };
/** `current` es falso si el hilo ha cambiado desde que se resumió. */
/** Lo que sostiene una persona en el hilo, con el mensaje en que se apoya. */
export type AiVoice = { messageId: number; name: string; email: string; text: string };
/** Las piezas de un resumen: de qué va, qué te toca, qué dice cada uno y los datos sueltos. */
export type AiSummaryParts = { lede: string; yours: string | null; voices: AiVoice[]; facts: { label: string; value: string }[] };
/** `parts` falta si el modelo solo supo dar texto; `answered`, si has respondido después de resumir. */
export type AiSummary = { text: string; parts: AiSummaryParts | null; model: string; createdAt: number; current: boolean; answered: boolean };
export type AiRewrite = { how: 'shorter' | 'formal' | 'friendly' | 'fix' } | { how: 'translate'; to: string };
export type AiCategory = 'needs_reply' | 'informative' | 'newsletter' | 'notification' | 'invoice';
export type AiTriage = { threadId: number; category: AiCategory; /** De 1 (puede esperar) a 3 (urgente). */ priority: number; gist: string; tasks: string[]; due: string | null; facts: { label: string; value: string }[] };
/** Texto que va llegando o, con `tool`, un paso del asistente que empieza (`done` falso) o acaba. */
export type AiEvent = { token: number; text?: string; tool?: string; label?: string; done?: boolean };
/** El asistente quiere cambiar algo y espera permiso. */
export type AiConfirm = { id: number; token: number; tool: string; summary: string; detail: string };
export type AiAnswer = { text: string; cut: boolean };
export type ViewPlacement = 'page' | 'panel';
export type ViewPermission = 'bodies' | 'modify' | 'ai' | 'network';
/** Lo que el usuario puede conceder: lo que se pide, más la IA de fuera del equipo. */
export type ViewGrant = 'bodies' | 'modify' | 'ai' | 'ai-remote' | 'network';
export type ViewManifest = { name: string; description: string; placement: ViewPlacement; permissions: ViewPermission[]; hosts: string[]; api: number };
/** Una View instalada. `origin`: `own`, `template:<clave>` o `imported`. */
export type View = { id: number; manifest: ViewManifest; origin: string; granted: ViewGrant[]; pinned: boolean; badge: string | null; createdAt: number; updatedAt: number; revision: number };
export type ViewRevision = { id: number; at: number; note: string };
/** Un intercambio con el constructor: lo pedido y lo respondido. */
export type ViewChatTurn = { q: string; a: string };
/** El constructor ha escrito una versión: hay que pintarla y decir cómo ha ido. */
export type ViewPreview = { token: number; id: number; manifest: ViewManifest; source: string; note: string };
export type ViewBuilt = { text: string; cut: boolean; spent: number | null };
/** Hasta dónde llega un agente; cada nivel incluye los anteriores. */
export type AgentLevel = 'read' | 'drafts' | 'reversible' | 'send';
/** Sobre qué correo puede actuar; nulo es «todo». */
export type AgentScope = { accounts: string[] | null; folders: number[] | null; deniedFolders: number[]; deniedSenders: string[] };
export type AgentClient = { id: number; name: string; kind: 'agent' | 'view' | 'assistant'; level: AgentLevel; scope: AgentScope; createdAt: number; lastSeen: number | null; revoked: boolean };
export type AuditEntry = { id: number; at: number; clientId: number | null; client: string; action: string; detail: string; outcome: string };
/** Algo que un agente ha pedido y espera a que el usuario lo confirme. */
export type Approval = { id: number; at: number; clientId: number | null; client: string; action: string; summary: string; payload: Record<string, unknown>; state: string };
export type AgentsInfo = { socket: string; supported: boolean };
/** Cuánto de una cuenta está indexado para buscar por significado. */
export type AiIndexStatus = { accountId: string; done: number; total: number; running: boolean; error: string | null };

/** Lo que ofrece un backend, sea el real o el de mentira. */
export interface Backend {
  listAccounts(): Promise<Account[]>;
  listFolders(accountId: string): Promise<Folder[]>;
  /** `folderId` nulo: todas las carpetas de la cuenta. */
  listThreads(accountId: string, folderId: number | null, limit: number, offset: number): Promise<Thread[]>;
  /** Mensajes del más antiguo al más reciente. `folderId` es la carpeta que se está mirando (nulo en «todas»). */
  getThread(threadId: number, folderId: number | null): Promise<Message[]>;
  searchThreads(accountId: string, query: string, limit: number): Promise<Thread[]>;
  /** Busca también en los servidores y guarda lo que falte. Avisa con `onFound`; deja de atender la búsqueda anterior. */
  searchServer(accountIds: string[], query: string, token: number): Promise<void>;
  cancelSearch(): Promise<void>;
  onFound(handler: (e: FoundEvent) => void): Promise<() => void>;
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
  /** Propone los servidores de una dirección. */
  discoverAccount(email: string): Promise<Discovery>;
  /** Comprueba que se puede entrar con esos datos y, solo entonces, guarda la cuenta. */
  addMailAccount(account: NewMailAccount): Promise<Account>;
  /** Quita la cuenta de este equipo (correo guardado y credenciales); no borra nada en el servidor. */
  removeAccount(accountId: string): Promise<void>;
  /** Borradores que todavía no están en la carpeta del servidor. */
  listLocalDrafts(accountId: string): Promise<SavedDraft[]>;
  /** Guarda en este equipo. Devuelve el identificador, que cambia si el borrador pasa a otra cuenta. */
  saveDraft(draftId: number | null, draft: DraftInput): Promise<number>;
  /** Abre para editarlo un borrador de la carpeta del servidor. */
  openDraft(messageId: number): Promise<SavedDraft>;
  /** Vuelve a abrir un borrador de este equipo. */
  resumeDraft(draftId: number): Promise<SavedDraft>;
  /** Sube al servidor lo guardado, sin dejar de escribir. */
  releaseDraft(draftId: number): Promise<void>;
  /** Deja de escribir y conserva el borrador. */
  closeDraft(draftId: number): Promise<void>;
  /** Lo borra de este equipo y del servidor. */
  discardDraft(draftId: number): Promise<void>;
  /** Con `cid`, es una imagen del texto. */
  attachFile(draftId: number, file: File, cid?: string): Promise<DraftFile>;
  draftFileData(draftId: number, fileId: number): Promise<ArrayBuffer>;
  /** Añade los adjuntos de otro mensaje para reenviarlo o, con `imagesOnly`, solo las imágenes que enseña su texto, para citarlo. */
  attachFromMessage(draftId: number, messageId: number, imagesOnly: boolean): Promise<DraftFile[]>;
  detachFile(draftId: number, fileId: number): Promise<void>;
  /** Lo pone a la espera de salir dentro de `delay` segundos. Cómo acaba llega con `onSent`. */
  sendDraft(draftId: number, delay: number): Promise<void>;
  /** Deshace un envío en espera. Falso si ya ha salido. */
  cancelSend(draftId: number): Promise<boolean>;
  setAccountIdentity(accountId: string, displayName: string, signature: string): Promise<void>;
  /** Ajustes que se han cambiado alguna vez. */
  listSettings(): Promise<Record<string, unknown>>;
  setSetting(key: string, value: unknown): Promise<void>;
  /** Personas conocidas que encajan con lo escrito, de más a menos probable. */
  suggestAddresses(text: string, limit: number): Promise<Address[]>;
  /** Contenido de un adjunto. La primera vez se pide al servidor. */
  attachmentData(messageId: number, index: number): Promise<ArrayBuffer>;
  /** Guarda el adjunto en Descargas y devuelve el nombre que le ha puesto. */
  saveAttachment(messageId: number, index: number): Promise<string>;
  openAttachment(messageId: number, index: number): Promise<void>;
  onSynced(handler: (e: SyncedEvent) => void): Promise<() => void>;
  onSyncStatus(handler: (s: SyncStatus) => void): Promise<() => void>;
  onSent(handler: (e: SentEvent) => void): Promise<() => void>;
  /** Lo pedido desde fuera que siga sin atender. */
  takeRequests(): Promise<AppRequest[]>;
  /** Avisa de que hay algo que recoger con `takeRequests`. */
  onRequest(handler: () => void): Promise<() => void>;
  /** Cuántos mensajes sin leer enseñar en el icono de la aplicación. */
  setUnread(count: number): Promise<void>;
  systemState(): Promise<SystemState>;
  changeSystem(change: SystemChange): Promise<void>;
  /** Como `searchThreads` y, si la cuenta está indexada, también por significado: lo más pertinente primero. */
  searchHybrid(accountId: string, query: string, limit: number): Promise<Thread[]>;
  aiIndexStatus(): Promise<AiIndexStatus[]>;
  /** Pone al día el índice según lo configurado: indexa lo que falte y borra lo de las cuentas que ya no se indexan. */
  aiIndexNow(): Promise<void>;
  /** Comprueba que el modelo calcula vectores; devuelve su tamaño. */
  aiTestEmbeddings(endpoint: string, model: string): Promise<number>;
  onIndex(handler: (s: AiIndexStatus) => void): Promise<() => void>;
  viewsList(): Promise<View[]>;
  viewSource(id: number, revision: number | null): Promise<string>;
  /** Instala una View propia o copiada de una plantilla. Empieza sin permisos. */
  viewCreate(manifest: ViewManifest, source: string, template: string | null): Promise<View>;
  viewUpdate(id: number, manifest: ViewManifest, source: string, note: string): Promise<View>;
  viewGrant(id: number, grants: ViewGrant[]): Promise<View>;
  viewPin(id: number, pinned: boolean): Promise<void>;
  viewDelete(id: number): Promise<void>;
  viewRevisions(id: number): Promise<ViewRevision[]>;
  viewRestore(id: number, revision: number): Promise<View>;
  /** Lo hablado con el constructor al hacer la View. */
  viewChat(id: number): Promise<ViewChatTurn[]>;
  viewChatSave(id: number, chat: ViewChatTurn[]): Promise<void>;
  /** Una llamada de una View a la API de datos, con sus permisos. */
  viewCall(id: number, method: string, params: unknown): Promise<unknown>;
  /** Guarda la View en la carpeta de descargas; devuelve el nombre del fichero. */
  viewExport(id: number): Promise<string>;
  /** Lo que trae un fichero de View, sin instalarla. */
  viewInspect(content: string): Promise<{ manifest: ViewManifest; source: string }>;
  viewImport(content: string): Promise<View>;
  /** Pide algo al constructor. El texto llega con `onAi` y cada versión que escribe, con `onViewPreview`. */
  viewBuild(chat: number, ask: string, current: string | null, limitMicros: number, token: number): Promise<ViewBuilt>;
  viewBuildForget(chat: number): Promise<void>;
  viewPreviewReport(id: number, report: string): Promise<void>;
  onViewPreview(handler: (p: ViewPreview) => void): Promise<() => void>;
  agentsInfo(): Promise<AgentsInfo>;
  agentsList(): Promise<AgentClient[]>;
  /** Da de alta un agente. La clave solo se devuelve esta vez. */
  agentCreate(name: string, level: AgentLevel, scope: AgentScope): Promise<{ client: AgentClient; token: string }>;
  agentUpdate(id: number, level: AgentLevel, scope: AgentScope): Promise<void>;
  agentRevoke(id: number): Promise<void>;
  agentsAudit(clientId: number | null, limit: number): Promise<AuditEntry[]>;
  approvalsPending(): Promise<Approval[]>;
  approvalResolve(id: number, approve: boolean): Promise<void>;
  onApprovals(handler: () => void): Promise<() => void>;
  aiConfig(): Promise<AiConfig>;
  aiSaveOptions(options: AiOptions): Promise<void>;
  /** Guarda el servicio y deja su clave en el llavero del sistema. Devuelve su identificador. */
  aiSaveEndpoint(input: AiEndpointInput): Promise<string>;
  aiRemoveEndpoint(id: string): Promise<void>;
  /** Conecta con el servicio y, si se indica un modelo, prueba lo que sabe hacer. */
  aiTestEndpoint(id: string, model: string): Promise<AiProbe>;
  aiUsage(): Promise<AiUsage>;
  /** Para la petición que se empezó con ese `token`. */
  aiCancel(token: number): Promise<void>;
  /** El resumen guardado, sin pedir nada. */
  aiSummary(threadId: number): Promise<AiSummary | null>;
  /** El texto va llegando con `onAi`. */
  aiSummarize(threadId: number, token: number, refresh: boolean): Promise<AiSummary>;
  aiDigest(accountIds: string[], token: number): Promise<string>;
  /** Escribe una respuesta al hilo o, sin él, un mensaje nuevo. */
  aiDraft(accountId: string, threadId: number | null, instruction: string, token: number): Promise<string>;
  aiRewrite(content: string, how: AiRewrite, token: number): Promise<string>;
  aiQuickReplies(threadId: number): Promise<string[]>;
  aiTriage(threadIds: number[]): Promise<AiTriage[]>;
  aiTriageNow(accountId: string): Promise<number>;
  aiAsk(chat: number, question: string, accountIds: string[], token: number): Promise<AiAnswer>;
  aiForgetChat(chat: number): Promise<void>;
  aiConfirm(id: number, allow: boolean): Promise<void>;
  onAi(handler: (e: AiEvent) => void): Promise<() => void>;
  onAiConfirm(handler: (e: AiConfirm) => void): Promise<() => void>;
  /** Hay conversaciones recién clasificadas en esa cuenta. */
  onTriage(handler: (accountId: string) => void): Promise<() => void>;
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
    searchServer: (accountIds, query, token) => invoke<void>('search_server', { accountIds, query, token }),
    cancelSearch: () => invoke<void>('cancel_search'),
    onFound: (handler) => listen<FoundEvent>('cuelebre://found', (e) => handler(e.payload)),
    setMark: (accountId, folderId, uids, mark, value) =>
      invoke<void>('set_mark', { accountId, folderId, uids, mark, value }),
    trashMessages: (accountId, folderId, uids) => invoke<number>('trash_messages', { accountId, folderId, uids }),
    moveMessages: (accountId, folderId, uids, destinationId) =>
      invoke<number>('move_messages', { accountId, folderId, uids, destinationId }),
    undoTasks: (accountId, taskIds) => invoke<number[] | null>('undo_tasks', { accountId, taskIds }),
    syncStatus: () => invoke<SyncStatus[]>('sync_status'),
    canAddGmailAccount: () => invoke<boolean>('can_add_gmail_account'),
    addGmailAccount: () => invoke<Account>('add_gmail_account'),
    discoverAccount: (email) => invoke<Discovery>('discover_account', { email }),
    addMailAccount: (account) => invoke<Account>('add_mail_account', { account }),
    removeAccount: (accountId) => invoke<void>('remove_account', { accountId }),
    listLocalDrafts: (accountId) => invoke<SavedDraft[]>('list_local_drafts', { accountId }),
    saveDraft: (draftId, draft) => invoke<number>('save_draft', { draftId, draft }),
    openDraft: (messageId) => invoke<SavedDraft>('open_draft', { messageId }),
    resumeDraft: (draftId) => invoke<SavedDraft>('resume_draft', { draftId }),
    releaseDraft: (draftId) => invoke<void>('release_draft', { draftId }),
    closeDraft: (draftId) => invoke<void>('close_draft', { draftId }),
    discardDraft: (draftId) => invoke<void>('discard_draft', { draftId }),
    // El contenido viaja en bruto; las cabeceras solo admiten ASCII, y URLSearchParams lo garantiza.
    attachFile: async (draftId, file, cid) =>
      invoke<DraftFile>('attach_file', await file.arrayBuffer(), {
        headers: { 'x-file': new URLSearchParams({ draft: String(draftId), name: file.name, type: file.type, ...(cid ? { cid } : {}) }).toString() },
      }),
    draftFileData: (draftId, fileId) => invoke<ArrayBuffer>('draft_file_data', { draftId, fileId }),
    attachFromMessage: (draftId, messageId, imagesOnly) => invoke<DraftFile[]>('attach_from_message', { draftId, messageId, imagesOnly }),
    detachFile: (draftId, fileId) => invoke<void>('detach_file', { draftId, fileId }),
    sendDraft: (draftId, delay) => invoke<void>('send_draft', { draftId, delay }),
    cancelSend: (draftId) => invoke<boolean>('cancel_send', { draftId }),
    setAccountIdentity: (accountId, displayName, signature) => invoke<void>('set_account_identity', { accountId, displayName, signature }),
    listSettings: () => invoke<Record<string, unknown>>('list_settings'),
    setSetting: (key, value) => invoke<void>('set_setting', { key, value }),
    suggestAddresses: (text, limit) => invoke<Address[]>('suggest_addresses', { text, limit }),
    attachmentData: (messageId, index) => invoke<ArrayBuffer>('attachment_data', { messageId, index }),
    saveAttachment: (messageId, index) => invoke<string>('save_attachment', { messageId, index }),
    openAttachment: (messageId, index) => invoke<void>('open_attachment', { messageId, index }),
    onSynced: (handler) => listen<SyncedEvent>('cuelebre://synced', (e) => handler(e.payload)),
    onSyncStatus: (handler) => listen<SyncStatus>('cuelebre://sync-status', (e) => handler(e.payload)),
    takeRequests: () => invoke<AppRequest[]>('take_requests'),
    onRequest: (handler) => listen('cuelebre://request', () => handler()),
    setUnread: (count) => invoke<void>('set_unread', { count }),
    systemState: () => invoke<SystemState>('system_state'),
    changeSystem: (change) => invoke<void>('change_system', { change }),
    onSent: (handler) => listen<SentEvent>('cuelebre://sent', (e) => handler(e.payload)),
    searchHybrid: (accountId, query, limit) => invoke<Thread[]>('search_hybrid', { accountId, query, limit }),
    aiIndexStatus: () => invoke<AiIndexStatus[]>('ai_index_status'),
    aiIndexNow: () => invoke<void>('ai_index_now'),
    aiTestEmbeddings: (endpoint, model) => invoke<number>('ai_test_embeddings', { endpoint, model }),
    onIndex: (handler) => listen<AiIndexStatus>('cuelebre://index', (e) => handler(e.payload)),
    viewsList: () => invoke<View[]>('views_list'),
    viewSource: (id, revision) => invoke<string>('view_source', { id, revision }),
    viewCreate: (manifest, source, template) => invoke<View>('view_create', { manifest, source, template }),
    viewUpdate: (id, manifest, source, note) => invoke<View>('view_update', { id, manifest, source, note }),
    viewGrant: (id, grants) => invoke<View>('view_grant', { id, grants }),
    viewPin: (id, pinned) => invoke<void>('view_pin', { id, pinned }),
    viewDelete: (id) => invoke<void>('view_delete', { id }),
    viewRevisions: (id) => invoke<ViewRevision[]>('view_revisions', { id }),
    viewRestore: (id, revision) => invoke<View>('view_restore', { id, revision }),
    viewChat: (id) => invoke<ViewChatTurn[]>('view_chat', { id }),
    viewChatSave: (id, chat) => invoke<void>('view_chat_save', { id, chat }),
    viewCall: (id, method, params) => invoke<unknown>('view_call', { id, method, params }),
    viewExport: (id) => invoke<string>('view_export', { id }),
    viewInspect: (content) => invoke<{ manifest: ViewManifest; source: string }>('view_inspect', { content }),
    viewImport: (content) => invoke<View>('view_import', { content }),
    viewBuild: (chat, ask, current, limitMicros, token) => invoke<ViewBuilt>('view_build', { chat, ask, current, limitMicros, token }),
    viewBuildForget: (chat) => invoke<void>('view_build_forget', { chat }),
    viewPreviewReport: (id, report) => invoke<void>('view_preview_report', { id, report }),
    onViewPreview: (handler) => listen<ViewPreview>('cuelebre://view-preview', (e) => handler(e.payload)),
    agentsInfo: () => invoke<AgentsInfo>('agents_info'),
    agentsList: () => invoke<AgentClient[]>('agents_list'),
    agentCreate: (name, level, scope) => invoke<{ client: AgentClient; token: string }>('agent_create', { name, level, scope }),
    agentUpdate: (id, level, scope) => invoke<void>('agent_update', { id, level, scope }),
    agentRevoke: (id) => invoke<void>('agent_revoke', { id }),
    agentsAudit: (clientId, limit) => invoke<AuditEntry[]>('agents_audit', { clientId, limit }),
    approvalsPending: () => invoke<Approval[]>('approvals_pending'),
    approvalResolve: (id, approve) => invoke<void>('approval_resolve', { id, approve }),
    onApprovals: (handler) => listen<null>('cuelebre://approvals', () => handler()),
    aiConfig: () => invoke<AiConfig>('ai_config'),
    aiSaveOptions: (options) => invoke<void>('ai_save_options', { options }),
    aiSaveEndpoint: (input) => invoke<string>('ai_save_endpoint', { input }),
    aiRemoveEndpoint: (id) => invoke<void>('ai_remove_endpoint', { id }),
    aiTestEndpoint: (id, model) => invoke<AiProbe>('ai_test_endpoint', { id, model }),
    aiUsage: () => invoke<AiUsage>('ai_usage'),
    aiCancel: (token) => invoke<void>('ai_cancel', { token }),
    aiSummary: (threadId) => invoke<AiSummary | null>('ai_summary', { threadId }),
    aiSummarize: (threadId, token, refresh) => invoke<AiSummary>('ai_summarize', { threadId, token, refresh }),
    aiDigest: (accountIds, token) => invoke<string>('ai_digest', { accountIds, token }),
    aiDraft: (accountId, threadId, instruction, token) => invoke<string>('ai_draft', { accountId, threadId, instruction, token }),
    aiRewrite: (content, how, token) => invoke<string>('ai_rewrite', { content, how, token }),
    aiQuickReplies: (threadId) => invoke<string[]>('ai_quick_replies', { threadId }),
    aiTriage: (threadIds) => invoke<AiTriage[]>('ai_triage', { threadIds }),
    aiTriageNow: (accountId) => invoke<number>('ai_triage_now', { accountId }),
    aiAsk: (chat, question, accountIds, token) => invoke<AiAnswer>('ai_ask', { chat, question, accountIds, token }),
    aiForgetChat: (chat) => invoke<void>('ai_forget_chat', { chat }),
    aiConfirm: (id, allow) => invoke<void>('ai_confirm', { id, allow }),
    onAi: (handler) => listen<AiEvent>('cuelebre://ai', (e) => handler(e.payload)),
    onAiConfirm: (handler) => listen<AiConfirm>('cuelebre://ai-confirm', (e) => handler(e.payload)),
    onTriage: (handler) => listen<string>('cuelebre://triage', (e) => handler(e.payload)),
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
