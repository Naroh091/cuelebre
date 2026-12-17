// Atajos de redactar, responder y eliminar: ⌘ en macOS y Ctrl en el resto.
import { inTauri } from './api';
import { app } from './app.svelte';
import { compose } from './compose.svelte';
import { ui } from './ui.svelte';

export type Command = 'new' | 'reply' | 'replyAll' | 'trash';

export const mac = /Mac|iPhone|iPad/.test(navigator.platform);
export const KEYS: Record<Command, string> = mac
  ? { new: '⌘N', reply: '⌘R', replyAll: '⇧⌘R', trash: '⌫' }
  : { new: 'Ctrl N', reply: 'Ctrl R', replyAll: 'Ctrl Mayús R', trash: 'Supr' };

export function runCommand(c: Command) {
  // Con un diálogo, la paleta o la vista rápida delante, no se abre nada por detrás.
  if (app.paletteOpen || ui.confirm || app.introId || app.quick || !app.accounts.length) return;
  if (c === 'trash') {
    // Escribiendo, esa tecla borra texto, aunque la orden venga del menú.
    if (app.openThread && !document.activeElement?.closest('input, textarea, select, [contenteditable]')) void app.trash(app.openThread);
  } else if (c === 'new') compose.startNew();
  else compose.respondLast(c);
}

export const UNDO_KEY = mac ? '⌘Z' : 'Ctrl Z';
/** ⌘Z, sin ⇧ (que es rehacer). No pasa por el menú: allí «Deshacer» es el del texto que se está escribiendo. */
export function isUndo(e: KeyboardEvent): boolean {
  return (mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'z';
}

/** Qué orden pide una tecla, o nulo. */
export function commandFor(e: KeyboardEvent): Command | null {
  if (e.altKey || !(mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey)) return null;
  const k = e.key.toLowerCase();
  if (k === 'n' && !e.shiftKey) return 'new';
  if (k === 'r') return e.shiftKey ? 'replyAll' : 'reply';
  return null;
}

/** En la aplicación de macOS los atajos con ⌘ son del menú (src-tauri/src/menu.rs), que avisa con un evento. */
export const fromMenu = inTauri && mac;

export async function listenMenu(): Promise<void> {
  if (!fromMenu) return;
  const { listen } = await import('@tauri-apps/api/event');
  await listen<Command>('cuelebre://command', (e) => runCommand(e.payload));
}
