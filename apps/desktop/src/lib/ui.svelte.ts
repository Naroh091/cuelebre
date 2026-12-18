// Capas flotantes compartidas: un menú anclado a un botón y un diálogo de confirmación propio.
import type { IconName } from './icons';

export type MenuItem = { label: string; icon?: IconName | string; hint?: string; danger?: boolean; run: () => void };
type MenuState = { x: number; y: number; right: boolean; title: string | null; items: MenuItem[]; anchor: HTMLElement };
type ConfirmState = { title: string; body: string; action: string; run: () => void; focusBack: HTMLElement | null };

export type PrefsSection = 'general' | 'write' | 'accounts' | 'ai' | 'agents' | 'privacy' | 'keys';

class UiState {
  menu = $state<MenuState | null>(null);
  confirm = $state<ConfirmState | null>(null);
  /** Apartado abierto de las preferencias; nulo si están cerradas. */
  prefs = $state<PrefsSection | null>(null);
  /** Diálogo para añadir una cuenta con contraseña. */
  addAccount = $state(false);

  openMenu(anchor: HTMLElement, items: MenuItem[], title: string | null = null) {
    const r = anchor.getBoundingClientRect();
    const right = r.left > innerWidth - 260;
    this.menu = { x: right ? innerWidth - r.right : r.left, y: Math.min(r.bottom + 4, innerHeight - 60), right, title, items, anchor };
  }

  closeMenu(refocus = true) {
    const m = this.menu;
    if (!m) return false;
    this.menu = null;
    if (refocus) m.anchor.focus();
    return true;
  }

  ask(title: string, body: string, action: string, run: () => void) {
    this.confirm = { title, body, action, run, focusBack: document.activeElement instanceof HTMLElement ? document.activeElement : null };
  }

  closeConfirm(accept = false) {
    const c = this.confirm;
    if (!c) return false;
    this.confirm = null;
    c.focusBack?.focus();
    if (accept) c.run();
    return true;
  }
}

export const ui = new UiState();
