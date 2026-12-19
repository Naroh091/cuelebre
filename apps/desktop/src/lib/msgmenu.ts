// Lo que se puede hacer con un solo correo de una conversación: lo mismo desde la bandeja que desde la lectura.
import type { Message, Thread } from './api';
import { app } from './app.svelte';
import { compose } from './compose.svelte';
import type { MenuItem } from './ui.svelte';

export function messageItems(t: Thread, m: Message): MenuItem[] {
  const items: MenuItem[] = [{ label: 'Responder', icon: 'reply', run: () => compose.respond('reply', t, m) }];
  if (m.to.length + m.cc.length > 1) items.push({ label: 'Responder a todos', icon: 'replyall', run: () => compose.respond('replyAll', t, m) });
  items.push(
    { label: 'Reenviar', icon: 'forward', run: () => compose.respond('forward', t, m) },
    { label: 'Marcar como no leído desde aquí', icon: 'mail', sep: true, run: () => void app.unreadFrom(t, m) },
  );
  const archive = app.canArchiveMessage(t, m);
  if (archive) items.push({ label: 'Archivar solo este correo', icon: 'archive', sep: true, run: () => void app.archiveMessage(t, m) });
  items.push({ label: 'Eliminar solo este correo', icon: 'trash', danger: true, sep: !archive, run: () => void app.trashMessage(t, m) });
  return items;
}
