// Las Views que vienen de serie. Al usar una se copia: la copia es del usuario y puede cambiarla.
import type { ViewManifest } from '../lib/api';
import remitente from './templates/remitente.html?raw';
import remitentes from './templates/remitentes.html?raw';
import resumen from './templates/resumen.html?raw';
import tablero from './templates/tablero.html?raw';

export type Template = { key: string; manifest: ViewManifest; source: string };

const make = (key: string, source: string, manifest: Omit<ViewManifest, 'hosts' | 'api'>): Template => ({ key, source, manifest: { ...manifest, hosts: [], api: 1 } });

export const TEMPLATES: Template[] = [
  make('resumen', resumen, { name: 'Resumen', description: 'Lo que tienes sin leer, quién te ha escrito esta semana y cuánto correo llega cada día.', placement: 'page', permissions: [] }),
  make('tablero', tablero, { name: 'Tablero', description: 'Tres columnas para llevar las conversaciones que tienes entre manos. No cambia nada en el correo.', placement: 'page', permissions: [] }),
  make('remitentes', remitentes, { name: 'Quién te escribe más', description: 'Los remitentes con más correo, para ver qué boletines ya no lees y sacarlos de la bandeja.', placement: 'page', permissions: ['modify'] }),
  make('remitente', remitente, { name: 'Con quién hablas', description: 'Junto a la conversación abierta: quién es, qué más habéis hablado y una nota tuya.', placement: 'panel', permissions: ['bodies'] }),
];
