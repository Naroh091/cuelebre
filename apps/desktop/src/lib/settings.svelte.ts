// Ajustes de comportamiento. Los guarda el núcleo, se aplican al momento y lo que no se ha cambiado nunca vale lo de serie.
import { api, errorText } from './api';

export type Settings = {
  /** Segundos que espera un mensaje antes de salir; 0 para no esperar. */
  undoSend: number;
  /** Poner la firma también al responder y reenviar. */
  signReplies: boolean;
  /** Cargar siempre las imágenes de la red que traen los mensajes. */
  remoteImages: boolean;
  /** Avisar del correo nuevo, con sonido y enseñando de quién es y qué dice. */
  notifications: boolean;
  notificationSound: boolean;
  notificationContent: boolean;
  /** Seguir recibiendo correo al cerrar la ventana. */
  background: boolean;
  /** Dar por leída una conversación al abrirla. */
  markRead: boolean;
  /** Lo último que se ha buscado, lo más reciente primero. */
  recentSearches: string[];
  /** Búsquedas guardadas, que salen en la barra lateral. */
  savedSearches: string[];
};

// Los de serie que lee el núcleo están también en src-tauri (notify.rs y system.rs).
const mac = /Mac|iPhone|iPad/.test(navigator.platform);

const DEFAULTS: Settings = { undoSend: 10, signReplies: true, remoteImages: false, notifications: true, notificationSound: true, notificationContent: true, background: mac, markRead: true, recentSearches: [], savedSearches: [] };
export const UNDO_SEND = [0, 5, 10, 20, 30];

class SettingsState {
  values = $state<Settings>({ ...DEFAULTS });

  async load() {
    const saved = await (await api()).listSettings();
    const next: Record<string, unknown> = { ...DEFAULTS };
    // Solo entra lo que se conoce y es del tipo que toca.
    for (const [key, value] of Object.entries(saved)) if (key in DEFAULTS && typeof value === typeof next[key] && Array.isArray(value) === Array.isArray(next[key])) next[key] = Array.isArray(value) ? value.filter((x) => typeof x === 'string') : value;
    this.values = next as Settings;
  }

  /** Cambia un ajuste. Devuelve el motivo si no se ha podido guardar. */
  async set<K extends keyof Settings>(key: K, value: Settings[K]): Promise<string | null> {
    const before = this.values[key];
    this.values[key] = value;
    try {
      await (await api()).setSetting(key, value);
      return null;
    } catch (e) {
      this.values[key] = before;
      return errorText(e);
    }
  }
}

export const settings = new SettingsState();
