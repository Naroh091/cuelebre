// Ajustes de comportamiento. Los guarda el núcleo, se aplican al momento y lo que no se ha cambiado nunca vale lo de serie.
import { api, errorText } from './api';

export type Settings = {
  /** Segundos que espera un mensaje antes de salir; 0 para no esperar. */
  undoSend: number;
  /** Poner la firma también al responder y reenviar. */
  signReplies: boolean;
  /** Cargar siempre las imágenes de la red que traen los mensajes. */
  remoteImages: boolean;
};

const DEFAULTS: Settings = { undoSend: 10, signReplies: true, remoteImages: false };
export const UNDO_SEND = [0, 5, 10, 20, 30];

class SettingsState {
  values = $state<Settings>({ ...DEFAULTS });

  async load() {
    const saved = await (await api()).listSettings();
    const next: Record<string, unknown> = { ...DEFAULTS };
    // Solo entra lo que se conoce y es del tipo que toca.
    for (const [key, value] of Object.entries(saved)) if (key in DEFAULTS && typeof value === typeof next[key]) next[key] = value;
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
