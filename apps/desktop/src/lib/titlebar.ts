// En macOS los botones de la ventana flotan sobre la cabecera. `data-lights` en la raíz dice que hay que
// dejarles sitio; a pantalla completa desaparecen y la cabecera lo recupera.
import { inTauri } from './api';

export async function trackWindowButtons(): Promise<void> {
  if (!inTauri || !/Mac/.test(navigator.platform)) return;
  const root = document.documentElement;
  root.dataset.lights = '';
  const { getCurrentWindow } = await import('@tauri-apps/api/window');
  const win = getCurrentWindow();
  const update = async () => {
    if (await win.isFullscreen()) delete root.dataset.lights;
    else root.dataset.lights = '';
  };
  await win.onResized(() => void update());
  await update();
}
