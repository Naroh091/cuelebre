// Deslizar una conversación con dos dedos en el panel táctil: a la derecha se archiva y a la izquierda se elimina.
// El gesto llega como desplazamiento horizontal (`wheel`), sin aviso de cuándo se levantan los dedos: se da por
// terminado cuando dejan de llegar eventos o ya solo queda la inercia.
import { inTauri } from './api';
import { app } from './app.svelte';
import { ICONS } from './icons';
import type { Thread } from './api';

const QUIET = 110;
const mac = /Mac/.test(navigator.platform);

/** Pausa sin eventos a partir de la cual se considera que empieza otro gesto. */
const NEW_GESTURE = 300;

// La inercia de un gesto ya resuelto no debe mover la fila que ocupa su sitio: se descarta todo hasta que haya una
// pausa. Se mide con la hora de los propios eventos y no con un temporizador, que se adelantaría si la interfaz va cargada.
let spent = false;
let lastWheel = 0;

/** Verdadero si el evento pertenece a un gesto que ya se ha resuelto. */
function leftover(e: WheelEvent): boolean {
  if (e.timeStamp - lastWheel > NEW_GESTURE) spent = false;
  lastWheel = e.timeStamp;
  return spent;
}

/** Verdadero si bajo el puntero hay algo que se desplaza de lado por su cuenta, como la tira de adjuntos. */
function scrollsSideways(from: EventTarget | null, until: HTMLElement): boolean {
  for (let el = from as HTMLElement | null; el && el !== until; el = el.parentElement) {
    if (el.matches('input, textarea, .composer')) return true;
    if (el.scrollWidth > el.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(el).overflowX)) return true;
  }
  return false;
}

/** `thread` devuelve la conversación del elemento, o nulo si ahora no se puede deslizar. El padre debe estar posicionado. */
export function swipe(node: HTMLElement, thread: () => Thread | null) {
  let offset = 0;
  let axis: 'x' | 'y' | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let under: HTMLDivElement | null = null;
  let settling = false;

  const limit = () => Math.min(130, node.offsetWidth * 0.35);
  const allowed = (t: Thread) => offset < 0 || app.canArchive(t);

  function paint(t: Thread) {
    if (!under) {
      under = document.createElement('div');
      under.className = 'swipe-under';
      under.setAttribute('aria-hidden', 'true');
      under.style.cssText = `left:${node.offsetLeft}px;top:${node.offsetTop}px;width:${node.offsetWidth}px;height:${node.offsetHeight}px`;
      node.parentElement?.append(under);
      node.classList.add('swiping');
    }
    const kind = offset > 0 ? 'archive' : 'trash';
    if (under.dataset.kind !== kind) {
      under.dataset.kind = kind;
      const label = document.createElement('span');
      label.textContent = kind === 'archive' ? 'Archivar' : 'Eliminar';
      const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      svg.setAttribute('viewBox', '0 0 24 24');
      const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
      path.setAttribute('d', ICONS[kind]);
      svg.append(path);
      under.replaceChildren(svg, label);
    }
    under.classList.toggle('armed', Math.abs(offset) >= limit() && allowed(t));
    place(offset);
  }

  /** Lo que se sale por la izquierda se recorta, para que no tape lo que haya al lado. */
  function place(x: number) {
    node.style.transform = `translateX(${x}px)`;
    node.style.clipPath = `inset(0 0 0 ${Math.max(0, -x)}px)`;
  }

  function clear() {
    under?.remove();
    under = null;
    node.classList.remove('swiping');
    node.style.transform = node.style.clipPath = node.style.transition = '';
    offset = 0;
    axis = null;
    settling = false;
  }

  function slideTo(x: number): Promise<void> {
    node.style.transition = 'transform 0.16s ease-out, clip-path 0.16s ease-out';
    place(x);
    return new Promise((done) => setTimeout(done, 170));
  }

  async function finish() {
    clearTimeout(timer);
    if (settling) return;
    const t = thread();
    if (axis !== 'x' || !under || !t) return clear();
    settling = true;
    spent = true;
    lastWheel = performance.now();
    if (Math.abs(offset) >= limit() && allowed(t)) {
      const archive = offset > 0;
      await slideTo(archive ? node.offsetWidth : -node.offsetWidth);
      await (archive ? app.archive(t) : app.trash(t));
    }
    // Si sigue aquí (se quedó corta, ha fallado o falta confirmar), vuelve a su sitio.
    if (node.isConnected) await slideTo(0);
    lastWheel = Math.max(lastWheel, performance.now());
    clear();
  }

  function onWheel(e: WheelEvent) {
    if (leftover(e) || settling) {
      // Desplazarse en vertical sí se permite enseguida.
      if (Math.abs(e.deltaX) > Math.abs(e.deltaY)) e.preventDefault();
      return;
    }
    if (e.deltaMode !== 0 || e.shiftKey || e.ctrlKey) return;
    clearTimeout(timer);
    timer = setTimeout(() => void finish(), QUIET);
    if (!axis) {
      if (!e.deltaX && !e.deltaY) return;
      const t = thread();
      axis = Math.abs(e.deltaX) > Math.abs(e.deltaY) * 1.5 && t && !scrollsSideways(e.target, node) ? 'x' : 'y';
    }
    if (axis !== 'x') return;
    const t = thread();
    if (!t) return clear();
    e.preventDefault();
    // Con el desplazamiento «natural» apagado, macOS invierte el signo; la fila debe seguir siempre a los dedos.
    const natural = !(inTauri && mac && (e as WheelEvent & { webkitDirectionInvertedFromDevice?: boolean }).webkitDirectionInvertedFromDevice === false);
    const step = natural ? -e.deltaX : e.deltaX;
    const past = Math.abs(offset) >= limit();
    if (past && Math.abs(step) < 2) return void finish();
    // Cuesta avanzar cuando ya está decidido, o si no hay nada que hacer en esa dirección.
    offset += past || (offset + step > 0 && !app.canArchive(t)) ? step * 0.25 : step;
    offset = Math.max(-node.offsetWidth, Math.min(node.offsetWidth, offset));
    paint(t);
  }

  node.addEventListener('wheel', onWheel, { passive: false });
  return {
    destroy() {
      clearTimeout(timer);
      node.removeEventListener('wheel', onWheel);
      under?.remove();
    },
  };
}
