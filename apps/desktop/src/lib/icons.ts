// Iconos de trazo propios (los de la maqueta), sobre una rejilla de 24.
export const ICONS = {
  inbox: 'M3 13h5l1.5 3h5L16 13h5M5 5h14l2 8v6H3v-6z',
  star: 'M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9L12 16.9 6.8 19.7l1-5.9L3.5 9.7l5.9-.8z',
  clock: 'M12 7v5l3 2M12 3a9 9 0 100 18 9 9 0 000-18z',
  draft: 'M4 20h4L19 9l-4-4L4 16zM13 7l4 4',
  send: 'M4 12l16-8-6 16-3-7z',
  archive: 'M3 5h18v4H3zM5 9v10h14V9M10 13h4',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13',
  tag: 'M3 12V4h8l10 10-8 8zM7.5 8h.01',
  folder: 'M3 6h6l2 2h10v11H3z',
  search: 'M11 4a7 7 0 100 14 7 7 0 000-14zM20 20l-4-4',
  mail: 'M3 6h18v12H3zM3 7l9 7 9-7',
  reply: 'M10 6l-6 6 6 6M4 12h10a6 6 0 016 6v1',
  replyall: 'M8 6l-6 6 6 6M13 6l-6 6 6 6M7 12h8a6 6 0 016 6v1',
  forward: 'M14 6l6 6-6 6M20 12H10a6 6 0 00-6 6v1',
  clip: 'M20 11l-8.5 8.5a5 5 0 01-7-7L13 4a3.5 3.5 0 015 5l-8.5 8.5a2 2 0 01-3-3L14 7',
  x: 'M6 6l12 12M18 6L6 18',
  plus: 'M12 5v14M5 12h14',
  sun: 'M12 8a4 4 0 100 8 4 4 0 000-8zM12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.5 1.5M17.5 17.5L19 19M5 19l1.5-1.5M17.5 6.5L19 5',
  moon: 'M20 14.5A8.5 8.5 0 019.5 4 8.5 8.5 0 1020 14.5z',
  user: 'M12 12a4 4 0 100-8 4 4 0 000 8zM4 20c1-4 4-6 8-6s7 2 8 6',
  check: 'M5 12l5 5 9-10',
  chev: 'M6 9l6 6 6-6',
  shield: 'M12 3l8 3v6c0 5-3.5 8-8 9-4.500-1-8-4-8-9V6z',
  sync: 'M4 12a8 8 0 0114-5l2 2M20 5v4h-4M20 12a8 8 0 01-14 5l-2-2M4 19v-4h4',
  move: 'M3 6h6l2 2h10v11H3zM10 14h6M14 11l3 3-3 3',
  wifioff: 'M3 3l18 18M5 12a10 10 0 014-2.5M19 12a10 10 0 00-5-3M8.5 15.5a5 5 0 017 0M12 19h.01',
  alert: 'M12 4l9 16H3zM12 10v5M12 17.5h.01',
  brush:
    'M20 4c-3.5 1.5-7 5-9.5 9.5l2 2C17 13 19.5 8 20 4zM9 14.5c-2.3 0-3.8 1.4-3.8 3.6 0 1-.9 1.700-2.2 1.900 4.800 1.500 8.300-.4 8.300-3.300 0-1.200-1-2.200-2.300-2.200z',
} as const;

export type IconName = keyof typeof ICONS;
