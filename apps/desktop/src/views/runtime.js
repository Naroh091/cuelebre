// Lo que Cuelebre pone dentro de cada View antes que su código: el objeto `cuelebre`.
// Este fichero viaja tal cual dentro del iframe y la política de contenido de la aplicación lo
// reconoce por su huella: si cambia una letra, hay que actualizar la huella (lo comprueba una prueba).
(() => {
  'use strict';
  const host = window.parent;
  const waiting = new Map();
  const listeners = new Map();
  let next = 1;
  let started = false;
  let ready;
  const context = new Promise((resolve) => (ready = resolve));
  const post = (message) => host.postMessage(Object.assign({ cuelebre: 1 }, message), '*');
  const brief = (error) => String((error && error.message) || error || 'error').slice(0, 300);

  function call(method, params) {
    return new Promise((resolve, reject) => {
      const id = next++;
      waiting.set(id, { resolve, reject });
      post({ type: 'call', id, method: String(method), params: params === undefined ? {} : params });
    });
  }

  function on(name, handler) {
    if (!listeners.has(name)) listeners.set(name, new Set());
    listeners.get(name).add(handler);
    return () => listeners.get(name).delete(handler);
  }

  function emit(name, detail) {
    for (const handler of listeners.get(name) || []) {
      try {
        handler(detail);
      } catch (error) {
        post({ type: 'error', message: brief(error) });
      }
    }
  }

  function paint(tokens, theme) {
    const root = document.documentElement;
    for (const name of Object.keys(tokens || {})) root.style.setProperty('--' + name, String(tokens[name]));
    if (theme) root.dataset.theme = theme;
  }

  // Una View no tiene red. La política de contenido corta casi todo; esto quita además las conexiones
  // directas entre equipos, que esa política no cubre en todos los motores.
  for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'RTCDataChannel', 'WebTransport', 'WebSocket', 'EventSource']) {
    try {
      Object.defineProperty(window, name, { value: undefined, writable: false, configurable: false });
    } catch (error) {
      // Si el motor no deja, queda la política de contenido.
    }
  }

  const api = (method) => (params) => call(method, params);
  window.cuelebre = Object.freeze({
    api: 1,
    /** Se resuelve con el contexto: { placement, theme, thread, mock }. */
    ready: context,
    call,
    on,
    accounts: api('accounts'),
    folders: api('folders'),
    threads: api('threads'),
    search: api('search'),
    thread: api('thread'),
    attachment: api('attachment'),
    counts: api('counts'),
    contacts: api('contacts'),
    archive: api('archive'),
    move: api('move'),
    mark: api('mark'),
    draft: api('draft'),
    badge: (text) => call('badge', { text }),
    data: Object.freeze({
      get: (key) => call('data.get', { key }),
      set: (key, value) => call('data.set', { key, value }),
      delete: (key) => call('data.delete', { key }),
      keys: () => call('data.keys'),
    }),
    ai: Object.freeze({ generate: api('ai.generate') }),
    open: Object.freeze({
      thread: (thread) => call('open.thread', { thread }),
      search: (query) => call('open.search', { query }),
      compose: api('open.compose'),
    }),
  });

  window.addEventListener('message', (event) => {
    if (event.source !== host) return;
    const message = event.data;
    if (!message || message.cuelebre !== 1) return;
    if (message.type === 'result') {
      const call = waiting.get(message.id);
      waiting.delete(message.id);
      if (!call) return;
      if (message.ok) call.resolve(message.value);
      else call.reject(Object.assign(new Error(message.error.message), { code: message.error.code }));
    } else if (message.type === 'init') {
      paint(message.tokens, message.context && message.context.theme);
      if (started) return;
      started = true;
      ready(message.context);
      try {
        // El código de la View llega aparte y se ejecuta aquí, ya con `cuelebre` a mano.
        new Function(message.code)();
      } catch (error) {
        post({ type: 'error', message: brief(error) });
      }
      requestAnimationFrame(() => post({ type: 'ready', height: document.documentElement.scrollHeight }));
    } else if (message.type === 'theme') {
      paint(message.tokens, message.theme);
      emit('theme', message.theme);
    } else if (message.type === 'event') {
      emit(message.name, message.detail);
    } else if (message.type === 'ping') {
      post({ type: 'pong', n: message.n });
    }
  });
  window.addEventListener('error', (event) => post({ type: 'error', message: brief(event.error || event.message) }));
  window.addEventListener('unhandledrejection', (event) => post({ type: 'error', message: brief(event.reason) }));
  new ResizeObserver(() => post({ type: 'size', height: document.documentElement.scrollHeight })).observe(document.documentElement);
  post({ type: 'hello' });
})();
