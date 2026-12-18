import { mount } from 'svelte';
import './styles/tokens.css';
import './styles/themes.css';
import './styles/base.css';
import './styles/scene.css';
import App from './App.svelte';
import { inTauri } from './lib/api';
import { listenMenu } from './lib/shortcuts';
import { trackWindowButtons } from './lib/titlebar';

// La aplicación solo arranca como página principal. Dentro de un marco (una View que navegase hasta
// aquí, por ejemplo) no hace nada: así nadie la maneja desde fuera.
if (window.top !== window.self) throw new Error('Cuelebre no funciona dentro de un marco');

const target = document.getElementById('app');
if (!target) throw new Error('Falta el elemento #app');

// Dentro de la aplicación no hay consola a la vista: los fallos de la interfaz se envían al
// registro del programa, que sale por la terminal desde la que se arrancó.
if (inTauri) {
  const report = async (message: string) => {
    try {
      const { invoke } = await import('@tauri-apps/api/core');
      await invoke('report_ui_error', { message: message.slice(0, 2000) });
    } catch {
      // Si ni siquiera se puede avisar, no hay nada más que hacer.
    }
  };
  window.addEventListener('error', (event) => void report(`${event.message} (${event.filename}:${event.lineno})`));
  window.addEventListener('unhandledrejection', (event) => void report(`promesa rechazada: ${String(event.reason)}`));
  document.addEventListener('securitypolicyviolation', (event) => {
    // Los bloqueos dentro de un correo son lo esperado; solo interesan los de la propia interfaz.
    if (event.target === document) void report(`política de contenido: ${event.violatedDirective} bloqueó ${event.blockedURI}`);
  });
  if (import.meta.env.DEV) {
    setTimeout(() => {
      const count = (selector: string) => document.querySelectorAll(selector).length;
      void report(`arranque (solo en desarrollo): ${count('.row')} filas, ${count('iframe')} marcos, ${document.body.innerText.length} caracteres de texto`);
    }, 3000);
  }
}

void trackWindowButtons();
void listenMenu();

export default mount(App, { target });
