// Apariencia: modo, tema de color, escena, hora de la escena, permeado, grano y densidad.
// Se guarda en localStorage y se aplica como atributos y variables CSS en <html>.
import { MOMENTS, SCENES, SKY, THEMES, makeGrain, momentAt, sceneVars, veil, type MomentKey, type SceneKey, type ThemeKey } from './scene';

export type Look = {
  mode: 'light' | 'dark' | 'auto';
  color: ThemeKey;
  scene: SceneKey;
  time: 'auto' | MomentKey;
  /** Si la hora manda también en claro y oscuro */
  follow: boolean;
  reach: 'contenida' | 'amplia' | 'muy';
  grain: 'nada' | 'sutil' | 'marcado';
  density: 'comoda' | 'compacta';
  /** Qué mensaje de una conversación va primero */
  order: 'recent' | 'oldest';
};

const KEY = 'cuelebre.apariencia';
const DEFAULTS: Look = { mode: 'auto', color: 'genciana', scene: 'cuelebre', time: 'auto', follow: false, reach: 'amplia', grain: 'sutil', density: 'comoda', order: 'recent' };
const PREVIEW_STEP = 2800;

const oneOf = <T extends string>(v: unknown, opts: readonly T[], fallback: T): T => (opts.includes(v as T) ? (v as T) : fallback);

function load(): Look {
  let o: Record<string, unknown> = {};
  try {
    o = (JSON.parse(localStorage.getItem(KEY) ?? '{}') as Record<string, unknown>) ?? {};
  } catch {
    o = {};
  }
  return {
    mode: oneOf(o.mode, ['light', 'dark', 'auto'], DEFAULTS.mode),
    color: oneOf(o.color, Object.keys(THEMES) as ThemeKey[], DEFAULTS.color),
    scene: oneOf(o.scene, SCENES.map((s) => s[0]), DEFAULTS.scene),
    time: oneOf(o.time, ['auto', ...MOMENTS.map((m) => m.k)], DEFAULTS.time),
    follow: o.follow === true,
    reach: oneOf(o.reach, ['contenida', 'amplia', 'muy'], DEFAULTS.reach),
    grain: oneOf(o.grain, ['nada', 'sutil', 'marcado'], DEFAULTS.grain),
    density: oneOf(o.density, ['comoda', 'compacta'], DEFAULTS.density),
    order: oneOf(o.order, ['recent', 'oldest'], DEFAULTS.order),
  };
}

class LookState {
  look = $state<Look>(load());
  /** Momento forzado mientras se enseña «Ver pasar el día» */
  preview = $state<MomentKey | null>(null);
  panelOpen = $state(false);
  #clock = $state(momentAt(new Date()));
  #systemDark = $state(false);
  #timer: ReturnType<typeof setTimeout> | undefined;

  moment = $derived<MomentKey>(this.preview ?? (this.look.time === 'auto' ? this.#clock : this.look.time));
  theme = $derived<'light' | 'dark'>(
    this.look.follow ? (SKY[this.moment].dark ? 'dark' : 'light') : this.look.mode === 'auto' ? (this.#systemDark ? 'dark' : 'light') : this.look.mode,
  );
  palette = $derived(THEMES[this.look.color]);

  /** Arranca relojes y escuchas. Devuelve la función que los detiene. */
  start(): () => void {
    makeGrain();
    const mq = matchMedia('(prefers-color-scheme: dark)');
    this.#systemDark = mq.matches;
    const onScheme = () => (this.#systemDark = mq.matches);
    // La hora se vuelve a mirar cada cinco minutos y al volver a la ventana.
    const tick = () => (this.#clock = momentAt(new Date()));
    const onVisible = () => !document.hidden && tick();
    mq.addEventListener('change', onScheme);
    const iv = setInterval(tick, 5 * 60 * 1000);
    addEventListener('focus', tick);
    document.addEventListener('visibilitychange', onVisible);
    const stop = $effect.root(() => {
      $effect(() => this.#apply());
    });
    return () => {
      stop();
      clearInterval(iv);
      clearTimeout(this.#timer);
      mq.removeEventListener('change', onScheme);
      removeEventListener('focus', tick);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }

  set<K extends keyof Look>(k: K, v: Look[K]) {
    this.look[k] = v;
    this.#save();
  }

  reset() {
    this.look = { ...DEFAULTS };
    this.#save();
  }

  /** Alterna claro y oscuro desde el botón de la cabecera (deja de seguir al sistema y a la hora). */
  toggleTheme() {
    this.look.follow = false;
    this.look.mode = this.theme === 'dark' ? 'light' : 'dark';
    this.#save();
  }

  /** Recorre los seis momentos y vuelve al que toca. */
  playDay() {
    clearTimeout(this.#timer);
    let i = 0;
    const step = () => {
      const m = MOMENTS[i++];
      this.preview = m ? m.k : null;
      if (m) this.#timer = setTimeout(step, PREVIEW_STEP);
    };
    step();
  }

  #save() {
    try {
      localStorage.setItem(KEY, JSON.stringify(this.look));
    } catch {
      // Sin almacenamiento la elección dura lo que la sesión.
    }
  }

  #apply() {
    const L = this.look;
    const t = this.palette;
    const mk = this.moment;
    const r = document.documentElement;
    const a = this.theme === 'dark' ? t.D : t.L;
    r.dataset.theme = this.theme;
    r.dataset.scene = L.scene;
    r.dataset.grain = L.grain;
    r.dataset.density = L.density;
    r.dataset.moment = mk;
    r.dataset.reach = L.reach;
    const set = (k: string, v: string) => r.style.setProperty(k, v);
    set('--h', String(t.h));
    set('--s', t.s + '%');
    set('--acc', a[0]);
    set('--acc-ink', a[1]);
    set('--acc-soft', a[2]);
    set('--acc-text', a[3]);
    set('--ac2', t.a2);
    const v = sceneVars(mk, L.scene, t);
    for (const [k, x] of Object.entries(v)) set(k, x);
    const m = SKY[mk];
    const solid = v['--s7'] ?? m.au[0];
    const au = L.scene === 'solido' ? [solid, solid] : m.au;
    set('--a1', au[0] ?? '');
    set('--a2', au[1] ?? '');
    const pa = L.scene === 'none' ? 0 : m.pa[!!m.dark === (this.theme === 'dark') ? 0 : 1];
    set('--pa', String(pa));
    set('--veil', L.reach === 'muy' && pa ? veil(pa) : 'none');
  }
}

export const look = new LookState();
