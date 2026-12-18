import { readFileSync } from 'node:fs';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// Tauri espera un puerto fijo y que Vite no borre la salida de Rust en la terminal.
const host = process.env.TAURI_DEV_HOST;
const appCsp = (): string => JSON.parse(readFileSync(new URL('./src-tauri/tauri.conf.json', import.meta.url), 'utf8')).app.security.csp;

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: 'ws', host, port: 1421 } : undefined,
    watch: { ignored: ['**/src-tauri/**'] },
  },
  // Para probar en un navegador con la misma política de contenido que lleva la aplicación.
  preview: { port: 1420, strictPort: true, headers: process.env.CUELEBRE_CSP ? { 'Content-Security-Policy': appCsp() } : undefined },
  envPrefix: ['VITE_', 'TAURI_ENV_'],
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    // Webviews que usa Tauri 2: WebView2 (Chromium) en Windows, WKWebView en macOS y WebKitGTK en Linux.
    target: process.env.TAURI_ENV_PLATFORM === 'windows' ? 'chrome111' : 'safari16.4',
    minify: !process.env.TAURI_ENV_DEBUG,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },
});
