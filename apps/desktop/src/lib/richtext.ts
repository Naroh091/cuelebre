// Texto con formato del redactor. El esquema del editor hace de lista blanca: de lo que se pega o se abre solo
// queda lo que tiene nodo o marca propios. El mensaje al que se responde va aparte, entero, en un nodo que no se
// edita y que se pinta en el mismo marco aislado que los mensajes recibidos (ver mailhtml.ts).
//
// Reglas para el HTML que no es de fiar: solo se analiza en documentos inertes (DOMParser), que no ejecutan ni
// cargan nada, y ninguna imagen de la red se pide nunca desde aquí.
import { Node as TiptapNode, getSchema, type Extensions, type JSONContent } from '@tiptap/core';
import { DOMParser as SchemaParser, DOMSerializer, type Node as DocNode, type Schema } from '@tiptap/pm/model';
import StarterKit from '@tiptap/starter-kit';
import { MAIL_SANDBOX, estimateHeight, mailDocument } from './mailhtml';

/** `reply`: se cita con una barra al lado. `forward`: se enseña tal cual. */
export type OriginalKind = 'reply' | 'forward';
/** Un mensaje citado entero, con su HTML ya limpio. */
export type Original = { kind: OriginalKind; html: string };
/** Lo escrito. En `html` y `text`, cada mensaje citado es una marca que apunta a `originals`. */
export type Body = { html: string; text: string; originals: Original[]; empty: boolean };
/** Lo que necesita el editor para enseñar imágenes guardadas en el borrador. */
export type ImageSource = {
  /** Dirección que puede usar un `<img>` de la interfaz. */
  url: (cid: string) => Promise<string>;
  /** El mismo HTML con sus imágenes `cid:` metidas dentro, para el marco aislado. */
  inline: (html: string) => Promise<string>;
};

const OWN = 'data-cuelebre';
const ORIGINAL = 'data-cuelebre-original';
const SIGNATURE = 'data-cuelebre-signature';
const mark = (i: number) => `\u0000${i}\u0000`;
const MARKS = /\u0000(\d+)\u0000/g;

const parse = (html: string) => new DOMParser().parseFromString(html, 'text/html');
export const escapeHtml = (s: string) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c] ?? c);

// ---------- Nodos propios ----------

const Image = TiptapNode.create<{ images: ImageSource | null }>({
  name: 'image',
  group: 'inline',
  inline: true,
  draggable: true,
  addOptions: () => ({ images: null }),
  addAttributes: () => ({ src: { default: '' }, alt: { default: '' }, width: { default: null } }),
  parseHTML: () => [
    {
      tag: 'img',
      getAttrs: (el) => {
        const src = el.getAttribute('data-src') ?? el.getAttribute('src') ?? '';
        if (!/^(cid:|https?:)/i.test(src)) return false;
        const width = Number.parseInt(el.getAttribute('width') ?? '', 10);
        return { src, alt: el.getAttribute('alt') ?? '', width: width > 0 ? width : null };
      },
    },
  ],
  // Con `data-src`: al copiar, el editor crea estos elementos en la propia interfaz y un `src` pediría la imagen.
  renderHTML: ({ node }) => ['img', { 'data-src': node.attrs.src, alt: node.attrs.alt, width: node.attrs.width }],
  addNodeView() {
    return ({ node }) => {
      const dom = document.createElement('span');
      dom.className = 'rt-img';
      const src = String(node.attrs.src);
      if (/^cid:/i.test(src)) {
        const img = document.createElement('img');
        img.alt = String(node.attrs.alt);
        if (node.attrs.width) img.width = Number(node.attrs.width);
        dom.append(img);
        this.options.images?.url(src.slice(4)).then(
          (url) => (img.src = url),
          () => (dom.textContent = 'No se ha podido enseñar la imagen'),
        );
      } else {
        dom.classList.add('remote');
        dom.textContent = `Imagen de ${URL.canParse(src) ? new URL(src).host : 'internet'}`;
        dom.title = 'Se envía, pero aquí no se carga';
      }
      return { dom };
    };
  },
});

const Signature = TiptapNode.create({
  name: 'signature',
  group: 'block',
  content: 'block+',
  defining: true,
  parseHTML: () => [{ tag: `div[${SIGNATURE}]` }, { tag: 'div.gmail_signature' }],
  renderHTML: () => ['div', { [SIGNATURE]: '1' }, 0],
});

const OriginalNode = TiptapNode.create<{ images: ImageSource | null }>({
  name: 'original',
  group: 'block',
  atom: true,
  selectable: true,
  addOptions: () => ({ images: null }),
  addAttributes: () => ({ html: { default: '' }, kind: { default: 'reply' } }),
  parseHTML: () => [
    {
      tag: `div[${ORIGINAL}]`,
      getAttrs: (el) => ({ html: cleanOriginal(el.getAttribute('data-html') ?? ''), kind: el.getAttribute(ORIGINAL) === 'forward' ? 'forward' : 'reply' }),
    },
  ],
  // El HTML va en un atributo, nunca como contenido: así no se interpreta en la interfaz.
  renderHTML: ({ node }) => ['div', { [ORIGINAL]: node.attrs.kind, 'data-html': node.attrs.html }],
  addNodeView() {
    return ({ node, editor, getPos }) => {
      const html = String(node.attrs.html);
      const dom = document.createElement('div');
      dom.className = 'rt-original';
      dom.contentEditable = 'false';
      const bar = document.createElement('div');
      bar.className = 'rt-bar';
      const label = document.createElement('span');
      label.textContent = node.attrs.kind === 'forward' ? 'Mensaje reenviado' : 'Mensaje citado';
      const button = (text: string, title: string, run: (from: number) => void) => {
        const b = document.createElement('button');
        b.type = 'button';
        b.textContent = text;
        b.title = title;
        b.onclick = () => {
          const from = getPos();
          if (from !== undefined && editor.isEditable) run(from);
        };
        return b;
      };
      const range = (from: number) => ({ from, to: from + node.nodeSize });
      bar.append(
        label,
        button('Pasar a texto', 'Convierte la cita en texto, para responder entre líneas', (from) => {
          const lines = linesHtml(originalText({ kind: 'forward', html }));
          const content = fromHtml(node.attrs.kind === 'forward' ? lines : `<blockquote>${lines}</blockquote>`, []).content ?? [];
          editor.chain().focus().insertContentAt(range(from), content).run();
        }),
        button('Quitar', 'Quita la cita del mensaje', (from) => editor.chain().focus().deleteRange(range(from)).run()),
      );
      const frame = document.createElement('iframe');
      frame.title = label.textContent;
      frame.setAttribute('sandbox', MAIL_SANDBOX);
      frame.referrerPolicy = 'no-referrer';
      frame.tabIndex = -1;
      frame.style.height = `${Math.min(300, Math.max(90, estimateHeight(html, 640)))}px`;
      frame.srcdoc = mailDocument(html, false);
      if (/cid:/i.test(html)) void this.options.images?.inline(html).then((full) => (frame.srcdoc = mailDocument(full, false)));
      dom.append(bar, frame);
      return { dom, stopEvent: (e) => e.target instanceof HTMLButtonElement, ignoreMutation: () => true };
    };
  },
});

/** Salto de línea solo con ⇧ Intro: ⌘ Intro envía. */
const LineBreak = TiptapNode.create({
  name: 'hardBreak',
  group: 'inline',
  inline: true,
  selectable: false,
  parseHTML: () => [{ tag: 'br' }],
  renderHTML: () => ['br'],
  renderText: () => '\n',
  addKeyboardShortcuts() {
    return { 'Shift-Enter': () => this.editor.commands.insertContent({ type: 'hardBreak' }) };
  },
});

export function extensions(images: ImageSource | null): Extensions {
  return [
    StarterKit.configure({
      hardBreak: false,
      trailingNode: false,
      heading: { levels: [1, 2, 3] },
      link: { openOnClick: false, autolink: true, linkOnPaste: true, defaultProtocol: 'https', protocols: ['mailto', 'tel'], HTMLAttributes: { target: null, rel: null, class: null } },
    }),
    LineBreak,
    Signature,
    Image.configure({ images }),
    OriginalNode.configure({ images }),
  ];
}

let cached: Schema | null = null;
const schema = (): Schema => (cached ??= getSchema(extensions(null)));

// ---------- Mensajes citados ----------

/** HTML de un mensaje recibido, sin lo que no debe viajar dentro de otro. */
export function cleanOriginal(html: string): string {
  const doc = parse(html);
  doc.querySelectorAll('script, link, meta, base, title, object, embed, iframe, noscript, template').forEach((el) => el.remove());
  for (const el of doc.querySelectorAll('*')) {
    for (const { name, value } of [...el.attributes]) {
      const url = name === 'href' || name === 'src' || name === 'action' || name === 'xlink:href';
      if (/^on/i.test(name) || name.startsWith(OWN) || (url && /^(javascript|vbscript):/i.test(value.replace(/[\u0000-\u0020]/g, '')))) el.removeAttribute(name);
    }
  }
  const styles = [...doc.head.querySelectorAll('style')].map((s) => s.outerHTML).join('');
  // El fondo y el color que el mensaje ponía en <body> pasan a una caja.
  const { body } = doc;
  const look = [body.getAttribute('style'), body.getAttribute('bgcolor') && `background-color:${body.getAttribute('bgcolor')}`].filter(Boolean).join(';');
  const inner = styles + body.innerHTML.trim();
  if (!look) return inner;
  const box = doc.createElement('div');
  box.setAttribute('style', look);
  box.innerHTML = inner;
  return box.outerHTML;
}

const BLOCKS = new Set(['ADDRESS', 'ARTICLE', 'BLOCKQUOTE', 'DD', 'DIV', 'DL', 'DT', 'FIGURE', 'FOOTER', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6', 'HEADER', 'HR', 'LI', 'MAIN', 'OL', 'P', 'PRE', 'SECTION', 'TABLE', 'TR', 'UL']);

/** Texto que se lee en un HTML. */
export function htmlToText(html: string): string {
  let out = '';
  const walk = (n: Node, pre: boolean) => {
    if (n.nodeType === 3) {
      const t = n.nodeValue ?? '';
      if (pre) out += t;
      else {
        const s = t.replace(/[\s\u00a0]+/g, ' ');
        out += /\s$/.test(out) || !out ? s.trimStart() : s;
      }
      return;
    }
    if (n.nodeType !== 1) return;
    const el = n as Element;
    const tag = el.tagName.toUpperCase();
    if (tag === 'STYLE' || tag === 'SCRIPT' || tag === 'HEAD') return;
    if (tag === 'BR') {
      out = `${out.trimEnd() === '' ? out : out.replace(/[ \t]+$/, '')}\n`;
      return;
    }
    const block = BLOCKS.has(tag);
    if (block && out && !out.endsWith('\n')) out += '\n';
    if (tag === 'LI') out += '- ';
    const keep = pre || tag === 'PRE' || /white-space:\s*pre/i.test(el.getAttribute('style') ?? '');
    el.childNodes.forEach((c) => walk(c, keep));
    if (tag === 'TD' || tag === 'TH') out += ' ';
    if (block && !out.endsWith('\n')) out += '\n';
    if (tag === 'P' || /^H\d$/.test(tag)) out += '\n';
  };
  walk(parse(html).body, false);
  return out
    .replace(/[ \t]+\n/g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

const texts = new Map<string, string>();
function originalText(o: Original): string {
  let text = texts.get(o.html);
  if (text === undefined) {
    text = htmlToText(o.html);
    if (texts.size > 20) texts.clear();
    texts.set(o.html, text);
  }
  return o.kind === 'forward' ? text : quoteLines(text);
}

const quoteLines = (text: string) =>
  text
    .split('\n')
    .map((l) => (l ? `> ${l}` : '>'))
    .join('\n');

/** Un párrafo por línea. */
export const linesHtml = (text: string) =>
  text
    .replace(/\r\n?/g, '\n')
    .split('\n')
    .map((l) => `<p>${escapeHtml(l)}</p>`)
    .join('');

// ---------- Del HTML al editor y vuelta ----------

/** Interpreta lo guardado o lo preparado para el editor. */
export function fromHtml(html: string, originals: Original[]): JSONContent {
  const { body } = parse(html);
  for (const el of body.querySelectorAll(`[${ORIGINAL}]`)) {
    const o = originals[Number(el.getAttribute(ORIGINAL))];
    if (!o) continue;
    el.setAttribute(ORIGINAL, o.kind);
    el.setAttribute('data-html', o.html);
  }
  // Un párrafo vacío lleva un salto para que se vea; aquí no hace falta.
  for (const p of body.querySelectorAll('p')) if (p.childNodes.length === 1 && p.firstChild?.nodeName === 'BR') p.replaceChildren();
  const doc = SchemaParser.fromSchema(schema()).parse(body);
  return doc.toJSON() as JSONContent;
}

/** Estilos en cada elemento: muchos programas de correo no miran otra cosa. */
const STYLES: [string, string][] = [
  ['p', 'margin:0'],
  ['ul, ol', 'margin:0;padding-left:28px'],
  ['blockquote', 'margin:0;padding-left:12px;border-left:3px solid #d3d7e3;color:#5c6276'],
  ['pre', 'margin:0;white-space:pre-wrap;font-family:ui-monospace,Menlo,Consolas,monospace'],
  ['img', 'max-width:100%;height:auto'],
];

export function toBody(doc: DocNode): Body {
  const inert = document.implementation.createHTMLDocument('');
  const box = inert.createElement('div');
  // El esquema del editor es igual que este, pero no es el mismo objeto.
  DOMSerializer.fromSchema(doc.type.schema).serializeFragment(doc.content, { document: inert }, box);
  const originals: Original[] = [];
  for (const el of box.querySelectorAll(`[${ORIGINAL}]`)) {
    const kind: OriginalKind = el.getAttribute(ORIGINAL) === 'forward' ? 'forward' : 'reply';
    originals.push({ kind, html: el.getAttribute('data-html') ?? '' });
    el.setAttribute(ORIGINAL, String(originals.length - 1));
    el.removeAttribute('data-html');
  }
  for (const [selector, style] of STYLES) for (const el of box.querySelectorAll(selector)) el.setAttribute('style', style);
  for (const p of box.querySelectorAll('p')) if (!p.hasChildNodes()) p.append(inert.createElement('br'));
  for (const img of box.querySelectorAll('img')) {
    img.setAttribute('src', img.getAttribute('data-src') ?? '');
    img.removeAttribute('data-src');
  }
  let n = 0;
  const text = blocksText(doc, () => mark(n++));
  let empty = true;
  doc.forEach((child) => {
    if (child.type.name === 'signature') return;
    if (child.type.name === 'original' || child.textContent.trim()) empty = false;
    child.descendants((x) => {
      if (x.type.name === 'image' || x.type.name === 'original') empty = false;
    });
  });
  return { html: box.innerHTML, text, originals, empty };
}

/** Deja un HTML como lo escribiría el editor, para saber después si se ha cambiado. */
export function normalize(html: string, originals: Original[] = []): Body {
  return toBody(schema().nodeFromJSON(fromHtml(html, originals)));
}

function blocksText(node: DocNode, original: () => string): string {
  const out: string[] = [];
  node.forEach((b) => out.push(blockText(b, original)));
  return out.join('\n');
}

function blockText(b: DocNode, original: () => string): string {
  switch (b.type.name) {
    case 'original':
      return original();
    case 'horizontalRule':
      return '----------';
    case 'signature':
      return `-- \n${blocksText(b, original)}`;
    case 'blockquote':
      return quoteLines(blocksText(b, original));
    case 'bulletList':
    case 'orderedList': {
      const items: string[] = [];
      const start = Number(b.attrs.start ?? 1);
      b.forEach((item, _o, i) => {
        const sign = b.type.name === 'bulletList' ? '- ' : `${start + i}. `;
        items.push(sign + blocksText(item, original).replace(/\n/g, `\n${' '.repeat(sign.length)}`));
      });
      return items.join('\n');
    }
  }
  let out = '';
  b.forEach((c, _o, i) => {
    if (c.type.name === 'hardBreak') out += '\n';
    else if (c.type.name === 'image') out += `[${c.attrs.alt || 'Imagen'}]`;
    else if (c.isText) {
      out += c.text ?? '';
      const href = String(c.marks.find((m) => m.type.name === 'link')?.attrs.href ?? '');
      const next = i + 1 < b.childCount ? b.child(i + 1) : null;
      // La dirección, al acabar el enlace y solo si no es lo que ya se lee.
      if (href && !next?.marks.some((m) => m.type.name === 'link' && m.attrs.href === href)) {
        const shown = href.replace(/^(mailto:|https?:\/\/)/i, '').replace(/\/$/, '');
        if (!b.textContent.includes(shown)) out += ` <${href}>`;
      }
    }
  });
  return out;
}

// ---------- Lo que se guarda ----------

/** Mensaje entero, con los mensajes citados en su sitio. */
export function assemble(b: Pick<Body, 'html' | 'text' | 'originals'>): { html: string; text: string } {
  const html = b.html.replace(new RegExp(`<div ${ORIGINAL}="(\\d+)"></div>`, 'g'), (_all, i: string) => {
    const o = b.originals[Number(i)];
    if (!o) return '';
    const inner = o.kind === 'reply' ? `<blockquote type="cite" style="margin:0;padding-left:12px;border-left:3px solid #d3d7e3">${o.html}</blockquote>` : o.html;
    return `<div ${ORIGINAL}="${o.kind}">${inner}</div>`;
  });
  const text = b.text.replace(MARKS, (_all, i: string) => {
    const o = b.originals[Number(i)];
    return o ? originalText(o) : '';
  });
  return { html: `<div ${OWN}="1" style="font:14px/1.5 system-ui,-apple-system,'Segoe UI',Roboto,Arial,sans-serif">${html}</div>`, text };
}

/** Lo contrario de `assemble`, también para borradores escritos en otro programa. */
export function disassemble(html: string | null, text: string): Body {
  if (html === null) return normalize(linesHtml(text));
  const { body } = parse(html);
  const own = body.querySelector(`:scope > [${OWN}]`);
  const root = own ?? body;
  const originals: Original[] = [];
  const put = (el: Element, o: Original) => {
    const place = el.ownerDocument.createElement('div');
    place.setAttribute(ORIGINAL, String(originals.length));
    originals.push({ kind: o.kind, html: cleanOriginal(o.html) });
    el.replaceWith(place);
  };
  if (own) {
    for (const el of root.querySelectorAll(`[${ORIGINAL}]`)) {
      const kind: OriginalKind = el.getAttribute(ORIGINAL) === 'forward' ? 'forward' : 'reply';
      put(el, { kind, html: (kind === 'reply' ? (el.querySelector(':scope > blockquote') ?? el) : el).innerHTML });
    }
  } else {
    // La cita que pone Gmail, o la primera de las que usan los demás.
    const quoted = root.querySelector('.gmail_quote_container, .gmail_quote') ?? root.querySelector('blockquote[type="cite"]');
    if (quoted) put(quoted, { kind: 'forward', html: quoted.outerHTML });
  }
  return normalize(root.innerHTML, originals);
}

/** Cita de un mensaje recibido, ya interpretable por `normalize`. */
export function quoted(kind: OriginalKind, intro: string[], html: string | null, text: string): { html: string; originals: Original[] } {
  const head = intro.map((l) => `<p>${escapeHtml(l)}</p>`).join('');
  const lines = text.split('\n').length;
  // Un texto corto se cita como texto, para poder contestar entre líneas.
  if (html === null && lines <= 400) {
    const body = linesHtml(text);
    return { html: head + (kind === 'reply' ? `<blockquote>${body}</blockquote>` : body), originals: [] };
  }
  const raw = html ?? `<div style="white-space:pre-wrap">${escapeHtml(text)}</div>`;
  return { html: `${head}<div ${ORIGINAL}="0"></div>`, originals: [{ kind, html: cleanOriginal(raw) }] };
}

export const signatureHtml = (signature: string) => (signature ? `<p></p><div ${SIGNATURE}="1">${signature}</div>` : '');
