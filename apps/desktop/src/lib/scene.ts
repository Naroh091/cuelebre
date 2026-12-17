// Escenas de la cabecera: tablas de momentos del día y dibujos SVG propios, recoloreados con variables CSS.
// El marcado que sale de aquí es estático y nuestro (nunca contiene datos de correo), por eso se pinta con {@html}.

export type MomentKey = 'amanecer' | 'mediodia' | 'tarde' | 'atardecer' | 'anochecer' | 'noche';
export type SceneKey = 'none' | 'solido' | 'degradado' | 'cuelebre' | 'costa' | 'hayedo' | 'horreo' | 'escamas';
export type ThemeKey = 'genciana' | 'musgo' | 'brezo' | 'cantabrico' | 'ocre' | 'teja' | 'pizarra';

type Quad = [acc: string, ink: string, soft: string, text: string];
export type Theme = { n: string; h: number; s: number; ah: number; sm: number; a2: string; L: Quad; D: Quad };

/** Temas de color: tono y saturación de las superficies, tono de la escena (ah, sm), color de la segunda cuenta
    y acento en claro (L) y oscuro (D): [acento, tinta sobre acento, acento suave, texto de acento]. */
export const THEMES: Record<ThemeKey, Theme> = {
  genciana: { n: 'Genciana', h: 230, s: 24, ah: 246, sm: 1, a2: '#D9881A', L: ['#4A3AD6', '#FFFFFF', '#E6E3FB', '#3F30C4'], D: ['#A49BFF', '#15123A', '#2B2856', '#B9B2FF'] },
  musgo: { n: 'Musgo', h: 110, s: 13, ah: 128, sm: 0.8, a2: '#C4701C', L: ['#2F6B3A', '#FFFFFF', '#DCEBDD', '#295F33'], D: ['#8FCB8A', '#0F2412', '#203B24', '#A5D9A0'] },
  brezo: { n: 'Brezo', h: 322, s: 13, ah: 322, sm: 0.85, a2: '#2E8F8A', L: ['#A0327A', '#FFFFFF', '#F6E0EE', '#8E2A6C'], D: ['#F09CCB', '#3A0F29', '#4A2140', '#F5B3D7'] },
  cantabrico: { n: 'Cantábrico', h: 200, s: 22, ah: 194, sm: 1, a2: '#D9792B', L: ['#0B6A86', '#FFFFFF', '#D6ECF2', '#095D76'], D: ['#6CC7E0', '#06262F', '#143C49', '#8AD5E9'] },
  ocre: { n: 'Ocre', h: 42, s: 20, ah: 40, sm: 1.1, a2: '#3F74B8', L: ['#8A5A00', '#FFFFFF', '#F4E7C6', '#7A4F00'], D: ['#E8B94F', '#2E2000', '#453610', '#F0C96B'] },
  teja: { n: 'Teja', h: 14, s: 16, ah: 12, sm: 1, a2: '#2F8088', L: ['#A83A22', '#FFFFFF', '#F8E1DA', '#96321C'], D: ['#F2957C', '#3A1208', '#4D2318', '#F6AC97'] },
  pizarra: { n: 'Pizarra', h: 215, s: 9, ah: 212, sm: 0.35, a2: '#C2478F', L: ['#2F3E50', '#FFFFFF', '#E1E6EC', '#2F3E50'], D: ['#B8C6D6', '#131B24', '#2C3541', '#C8D4E1'] },
};

export const SCENES: [SceneKey, string][] = [
  ['none', 'Ninguna'],
  ['solido', 'Color sólido'],
  ['degradado', 'Degradado'],
  ['cuelebre', 'Cuélebre'],
  ['costa', 'Costa'],
  ['hayedo', 'Hayedo'],
  ['horreo', 'Hórreo'],
  ['escamas', 'Escamas'],
];

/** Momentos del día. «from» es la hora local (decimal) en la que empieza cada franja; antes de la primera es de noche. */
export const MOMENTS: { k: MomentKey; n: string; s?: string; from: number }[] = [
  { k: 'amanecer', n: 'Amanecer', from: 6 },
  { k: 'mediodia', n: 'Mediodía', from: 9 },
  { k: 'tarde', n: 'Tarde temprana', s: 'Tarde', from: 14 },
  { k: 'atardecer', n: 'Atardecer', from: 18 },
  { k: 'anochecer', n: 'Anochecer', from: 20.5 },
  { k: 'noche', n: 'Noche', from: 22 },
];

type Sky = {
  top: string;
  low: string;
  sun: string;
  sx: number;
  sy: number | 'low' | 'set';
  /** Tres capas del paisaje: [saturación, luminosidad] */
  L: [number, number][];
  fog: number;
  st: number;
  mo: number;
  lt: number;
  sh: number;
  ry: number;
  solid: number;
  /** Opacidad del resplandor: [interfaz de la misma polaridad que el cielo, de la opuesta] */
  pa: [number, number];
  /** Colores del resplandor */
  au: [string, string];
  dark?: boolean;
};

/** Qué cambia en cada momento: cielo, astro, capas, niebla, estrellas, luna, luces, sombras y rayos. */
export const SKY: Record<MomentKey, Sky> = {
  amanecer: { top: '#B9CCE6', low: '#F7C8A6', sun: '#FFE7BF', sx: 380, sy: 'low', L: [[30, 77], [32, 61], [34, 43]], fog: 0.85, st: 0, mo: 0, lt: 0, sh: 0, ry: 0.55, solid: 62, pa: [0.62, 0.3], au: ['#F7C8A6', '#C9D3EA'] },
  mediodia: { top: '#8FBFEA', low: '#DCEEFA', sun: '#FFFBE8', sx: 640, sy: 24, L: [[38, 74], [40, 56], [44, 38]], fog: 0, st: 0, mo: 0, lt: 0, sh: 0, ry: 0, solid: 60, pa: [0.56, 0.26], au: ['#CFE6FA', '#9CC8EE'] },
  tarde: { top: '#9DBDE2', low: '#F4E7CC', sun: '#FFF1C9', sx: 700, sy: 42, L: [[36, 71], [38, 53], [42, 35]], fog: 0, st: 0, mo: 0, lt: 0, sh: 0.3, ry: 0.2, solid: 57, pa: [0.56, 0.28], au: ['#F4E3C0', '#AFC8E6'] },
  atardecer: { top: '#6A72B4', low: '#F7A369', sun: '#FFCB80', sx: 600, sy: 'low', L: [[30, 50], [32, 34], [34, 21]], fog: 0.15, st: 0, mo: 0, lt: 0.3, sh: 0.7, ry: 0.6, solid: 48, pa: [0.54, 0.32], au: ['#F7A369', '#8E84C2'] },
  anochecer: { top: '#222A56', low: '#8A5C86', sun: '#F7A369', sx: 600, sy: 'set', L: [[28, 33], [30, 23], [32, 14]], fog: 0, st: 0.45, mo: 0.55, lt: 1, sh: 0, ry: 0, solid: 36, pa: [0.78, 0.25], au: ['#9A6A96', '#4A4F92'], dark: true },
  noche: { top: '#0B1130', low: '#1D2950', sun: '#1D2950', sx: 600, sy: 'set', L: [[26, 24], [28, 16], [30, 9]], fog: 0.12, st: 1, mo: 1, lt: 0.85, sh: 0, ry: 0, solid: 25, pa: [0.9, 0.21], au: ['#3B4A92', '#27326E'], dark: true },
};

/** Dónde asoma el sol bajo en cada paisaje: [x, y] al amanecer (am) y al atardecer (pm). */
const SUN: Record<string, { am: [number, number]; pm: [number, number] }> = {
  cuelebre: { am: [570, 60], pm: [730, 74] },
  costa: { am: [566, 74], pm: [620, 74] },
  hayedo: { am: [560, 66], pm: [690, 66] },
  horreo: { am: [548, 54], pm: [752, 60] },
  escamas: { am: [520, 54], pm: [724, 40] },
};
const STARS: [number, number, number][] = [[310, 18, 1.1], [352, 44, 0.8], [398, 12, 1], [436, 58, 0.8], [520, 16, 1.2], [548, 40, 0.8], [590, 64, 0.9], [622, 22, 1], [668, 52, 0.8], [704, 14, 1.1], [742, 66, 0.9], [776, 36, 1], [330, 70, 0.7], [486, 72, 0.7], [640, 84, 0.6]];

/** Paradas del resplandor [radio, alfa] (las mismas que en scene.css; la segunda, la de «muy amplia», no llega a apagarse). Dentro de los paneles se pinta con un factor y un tope. */
const AU1: [number, number][] = [[0, 0.92], [0.2, 0.66], [0.42, 0.4], [0.64, 0.18], [0.84, 0.06], [1, 0]];
const AU2: [number, number][] = [[0, 0.74], [0.18, 0.52], [0.38, 0.36], [0.6, 0.28], [1, 0.22]];
const VEIL_FACTOR = 0.9;
const VEIL_CAP = 0.3;

export function momentAt(d: Date): MomentKey {
  const h = d.getHours() + d.getMinutes() / 60;
  let k: MomentKey = 'noche';
  for (const m of MOMENTS) if (h >= m.from) k = m.k;
  return k;
}
export const momentName = (k: MomentKey) => MOMENTS.find((m) => m.k === k)?.n ?? k;
export const sceneName = (k: SceneKey) => SCENES.find((s) => s[0] === k)?.[1] ?? k;

/** Variables CSS que recolorean una escena para un momento y un tema. */
export function sceneVars(mk: MomentKey, sk: SceneKey, t: Theme): Record<string, string> {
  const m = SKY[mk];
  const H = t.ah;
  const sat = (x: number) => Math.round(x * t.sm) + '%';
  const lo = (SUN[sk] ?? SUN.cuelebre!)[mk === 'amanecer' ? 'am' : 'pm'];
  const v: Record<string, string> = {
    '--k1': m.top,
    '--k2': m.low,
    '--s1': m.low,
    '--s5': (m.dark ? t.D : t.L)[0],
    '--s6': m.sun,
    '--s7': `hsl(${H} ${sat(40)} ${m.solid}%)`,
    '--sd': `hsl(${H} ${sat(30)} 7%)`,
    '--sx': (typeof m.sy === 'number' ? m.sx : lo[0]) + 'px',
    '--sy': (m.sy === 'low' ? lo[1] : m.sy === 'set' ? lo[1] + 80 : m.sy) + 'px',
    '--su': m.sy === 'set' ? '0' : '1',
    '--mo': String(m.mo),
    '--st': String(m.st),
    '--fg': String(m.fog),
    '--lt': String(m.lt),
    '--sh': String(m.sh),
    '--ry': String(m.ry),
  };
  m.L.forEach(([s, l], i) => {
    v['--s' + (i + 2)] = `hsl(${H} ${sat(s)} ${l}%)`;
  });
  return v;
}

/** El velo que tiñe los paneles en «muy amplia»: las elipses del resplandor, con factor y tope. */
export function veil(pa: number): string {
  const op = pa * 1.2;
  const g = (c: string, stops: [number, number][], geo: string) =>
    `radial-gradient(ellipse ${geo},${stops
      .map(([q, al]) => `color-mix(in srgb,var(${c}) ${(Math.min(VEIL_CAP, al * op * VEIL_FACTOR) * 100).toFixed(1)}%,transparent) ${q * 100}%`)
      .join(',')})`;
  return g('--a1', AU1, '48vw 36vh at 97% 0') + ',' + g('--a2', AU2, '142vw 142vh at 100% 0');
}

/** Copias del paisaje a la izquierda del dibujo: con seis, la escena llega a unos 4000 px de ancho. */
const TILES = 6;

function sceneSVG(k: SceneKey, uid: string, thumb: boolean): string {
  const air = `<rect width="800" height="150" fill="url(#sky${uid})"/><g class="stars">${STARS.map(([x, y, r]) => `<circle cx="${x}" cy="${y}" r="${r}"/>`).join('')}</g>`;
  const sky = `<defs><linearGradient id="sky${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" class="sa"/><stop offset=".72" class="sb"/></linearGradient></defs>${air}<circle class="sun g" r="31"/><circle class="sun" r="16"/><path class="moon" d="M0-14a14 14 0 1010 24A11 11 0 010-14z"/>`;
  const fog = '<path class="fogb" d="M0 112c110-12 230 8 400-2s290-10 400 2v24c-130-10-270 6-400 0s-280-8-400 0z"/>';
  let b = '';
  // Lo que se repite hacia la izquierda cuando la escena ocupa más que el dibujo; sin cuélebre, faro ni hórreo.
  let far = '';
  if (k === 'cuelebre') {
    const sp = 'M300 150C316 86 372 70 404 104S470 150 512 100S590 52 626 96S700 136 744 92S790 70 820 84';
    const hills = `<path class="f2" d="M0 150V96l60-22 50 18 70-44 60 40 50-20 70 34 60-48 54 36 66-30 60 26 70-40 60 30 70-22v96z"/>`;
    const near = `<path class="f3" d="M0 150v-30c40 0 90-10 140 0s110 10 170-4 100-14 150 0 90 16 150 6 120-6 190-6v34z"/>`;
    const front = `${fog}<path class="f4" d="M0 150v-10c80 0 160 6 260 2s160-18 270-12 170 14 270 4v16z"/>`;
    far = hills + near + front;
    b = `${hills}
<path class="k5" stroke-width="15" d="${sp}"/><path class="k1" stroke-width="2.6" stroke-dasharray="1.5 9" d="${sp}" opacity=".85"/>
${near}
<path class="lit" d="M236 120h2.5v2.5h-2.5zM243 123h2.5v2.5h-2.5zM250 121h2v2h-2zM588 120h2.5v2.5h-2.5zM596 123h2.5v2.5h-2.5zM603 121h2v2h-2z"/>
<path class="shd" d="M404 128l-96 22h60l70-20zM626 122l-104 28h64l74-24z"/>${front}`;
  } else if (k === 'costa') {
    const sea = '<rect class="f2" y="78" width="800" height="72"/>';
    const foam = '<path class="k1" stroke-width="1.6" d="M296 98h40M372 108h58M250 120h50M478 94h30M508 116h70M392 132h46M586 102h34M318 142h60M560 138h40" opacity=".7"/>';
    far = sea + foam + fog;
    b = `${sea}
<g class="glit"><path d="M-14 85h28M-9 92h18M-4 99h8M-11 107h22M-5 116h10M-8 126h16"/></g>
<path class="f3" d="M800 54c-40 2-70 0-96 6-20 5-26 14-44 16l-24 2h164z"/>
<path class="f3" d="M684 61l1.8-17h5.4l1.8 17zM685.5 41h6v3h-6z"/><path class="beam" d="M686 42.5L548 28v26z"/><path class="lit" d="M686 37h5v4h-5z"/>
${foam}${fog}
<path class="f4" d="M548 98c2-13 6-21 12-21s8 6 10 11 6 6 8 10z"/>
<path class="f4" d="M800 30c-30 0-58 2-76 10-14 6-10 22-18 34s-22 14-28 28-4 30-16 48v112h138z"/>
<path class="k5" stroke-width="3.5" d="M800 30c-30 0-58 2-76 10"/>
<path class="k1" stroke-width="2" d="M652 146c6-9 10-13 15-22M664 148c3-5 5-8 8-13" opacity=".8"/>`;
  } else if (k === 'hayedo') {
    const tr = (x: number, w: number, c: string) => `<path class="${c}" d="M${x} 150L${x + w * 0.2} 0h${w * 0.6}L${x + w} 150z"/>`;
    b =
      `<defs><linearGradient id="fog${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset=".3" class="st1" stop-opacity="0"/><stop offset="1" class="st1" stop-opacity=".9"/></linearGradient></defs>` +
      [118, 166, 214, 262, 316, 364, 412, 458, 506, 552, 598, 644, 692, 738, 782].map((x, i) => tr(x, 6 + (i % 3) * 1.5, 'f2')).join('') +
      '<rect class="f1" width="800" height="150" opacity=".35"/><path class="ray" d="M372 0h44L306 150h-76zM530 0h32L474 150h-64zM660 0h26L612 150h-54z"/>' +
      [150, 242, 348, 432, 524, 612, 708, 768].map((x, i) => tr(x, 11 + (i % 2) * 3, 'f3')).join('') +
      `<rect width="800" height="150" fill="url(#fog${uid})"/>` +
      [[322, 96], [402, 74], [470, 112], [556, 88], [590, 60], [636, 104], [694, 82], [748, 116]].map(([x, y]) => `<circle class="lit" cx="${x}" cy="${y}" r="1.7"/>`).join('') +
      ([[300, 22], [486, 26], [668, 20]] as [number, number][]).map(([x, w]) => tr(x, w, 'f4') + `<path class="k4" stroke-width="5" d="M${x + w * 0.55} 84q10-34 44-58M${x + w * 0.4} 62q-8-26-34-44"/>`).join('') +
      '<path class="f4" d="M0 150v-7c200-6 560-6 800 0v7z"/>' +
      [[380, 40], [455, 72], [560, 30], [610, 96], [720, 58], [410, 108], [540, 118], [640, 24]].map(([x, y]) => `<ellipse class="f5" cx="${x}" cy="${y}" rx="3.4" ry="1.9" transform="rotate(-30 ${x} ${y})"/>`).join('');
    far = b;
  } else if (k === 'horreo') {
    const back = `<path class="f2" d="M0 150V84c60 0 120-24 190-6s120 14 190-10 130-20 200 0 150-12 220-12v94z"/>
<path class="f3" d="M0 150v-34c80 0 180-20 280-6s170-28 290-30 150 22 230 20v50z"/>`;
    const front = `${fog}<path class="f4" d="M0 150v-12c120 0 260-4 380-6s240-22 420-10v28z"/>`;
    far = back + front;
    b = `${back}
<path class="k1" stroke-width="2" stroke-dasharray="5 6" d="M556 88c-12 20-58 28-92 62" opacity=".6"/>
<g transform="translate(18 0)"><path class="shd" d="M531 86h58l-118 34h-96zM636 92h6l-70 22h-30z"/>
<path class="f4" d="M531 86l3-18h5l3 18zM577 86l3-18h5l3 18zM527 65h19v3.5h-19zM573 65h19v3.5h-19z"/>
<rect class="f5" x="522" y="43" width="76" height="22"/>
<path class="k1" stroke-width="1.2" d="M534 46v19M546 46v19M558 46v19M570 46v19M582 46v19" opacity=".5"/>
<path class="f4" d="M511 46l32-25h34l32 25z"/>
<path class="f4" d="M602 88v-11h8v4h8v7z"/>
<path class="f4" d="M637 94v-16a14 14 0 114 0v16z"/></g>
<path class="f4" d="M690 102V87l14-10 14 10v15z"/><path class="lit" d="M700 89h7v7h-7z"/>${front}`;
  } else if (k === 'escamas') {
    let sc = '';
    for (let r = 9; r >= 0; r--) {
      const y = 22 + r * 14;
      for (let i = 0; i < 29; i++) {
        const x = 190 + i * 22 + (r % 2 ? 11 : 0);
        sc += `<circle class="${(i * 7 + r * 3) % 13 === 0 ? 'f5' : (i + r) % 3 ? 'f3' : 'f2'} sk" cx="${x}" cy="${y}" r="13"/>`;
      }
    }
    const e = 'M190 150C300 150 330 52 440 60S600 128 690 70 770 34 800 30';
    b = `<defs><clipPath id="cl${uid}"><path d="${e}V150z"/></clipPath></defs>
<path class="k3" stroke-width="2" d="M130 150C270 132 318 30 440 36S602 102 690 44 772 10 800 6"/>
<path class="k2" stroke-width="2" d="M60 150C240 116 306 8 440 12S604 76 690 18 774-14 800-18"/>
<g clip-path="url(#cl${uid})">${sc}</g><path class="k5" stroke-width="4" d="${e}"/>`;
    far = b;
  }
  const ground = k === 'costa' ? 'f2' : k === 'escamas' ? 'f3' : 'f4';
  if (thumb) return `<svg viewBox="340 0 460 150" preserveAspectRatio="xMidYMid slice" focusable="false" aria-hidden="true">${sky}${b}</svg>`;
  // Las colinas llegan planas a los bordes para que en la unión no haya un pico.
  // El paisaje sigue hacia la izquierda en copias alternas, una del revés y otra del derecho, para que casen los bordes.
  // Cada una mide un número entero de píxeles (scene.css); si no, se vería una raya en la unión. El suelo baja hasta donde haga falta.
  const copies = Array.from({ length: TILES }, (_, i) => `<use href="#far${uid}" transform="${i % 2 ? `translate(${-800 * (i + 1)})` : `translate(${-800 * i}) scale(-1 1)`}"/>`).join('');
  return `<svg viewBox="0 0 800 261" focusable="false" aria-hidden="true"><defs><g id="far${uid}">${air}${far}</g></defs>${copies}${sky}${b}<rect class="${ground}" x="${-800 * TILES}" y="149.5" width="${800 * (TILES + 1)}" height="3000"/></svg>`;
}

/** Marcado de una escena. `uid` distingue los degradados de cada copia; `thumb` recorta para las miniaturas. */
export function sceneHTML(k: SceneKey, uid: string, thumb = false): string {
  if (k === 'none') return '';
  const g = '<div class="grain"></div>';
  if (k === 'solido') return '<div class="fill" style="background-color:var(--s7)"></div>' + g;
  if (k === 'degradado') return '<div class="fill" style="background:linear-gradient(100deg,var(--k2),var(--k1) 38%,var(--s7) 80%,var(--ac2) 150%)"></div>' + g;
  return sceneSVG(k, uid, thumb) + g;
}

/** Grano: un único mosaico de ruido generado una vez en un canvas y usado como fondo repetido. */
export function makeGrain(): void {
  try {
    const n = 256;
    const c = document.createElement('canvas');
    c.width = c.height = n;
    const x = c.getContext('2d');
    if (!x) return;
    const im = x.createImageData(n, n);
    const d = im.data;
    let s = 20261214;
    const rnd = () => (s = (Math.imul(s, 1664525) + 1013904223) >>> 0) / 4294967296;
    for (let i = 0; i < d.length; i += 4) {
      const v = rnd() < 0.5 ? 0 : 255;
      d[i] = d[i + 1] = d[i + 2] = v;
      d[i + 3] = (rnd() * rnd() * 150) | 0;
    }
    x.putImageData(im, 0, 0);
    const r = document.documentElement.style;
    r.setProperty('--grain', `url(${c.toDataURL('image/png')})`);
    r.setProperty('--gs', (devicePixelRatio >= 2 ? 128 : 256) + 'px');
  } catch {
    // Sin canvas no hay grano; el resto de la escena funciona igual.
  }
}
