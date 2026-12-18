<script lang="ts">
  // Editor de texto con formato y su barra. Lo usan el redactor y las firmas.
  import { Editor } from '@tiptap/core';
  import { onMount, untrack } from 'svelte';
  import { extensions, fromHtml, toBody, type Body, type ImageSource, type Original } from '../lib/richtext';
  import Icon from './Icon.svelte';

  type Props = {
    html: string;
    originals?: Original[];
    label: string;
    placeholder?: string;
    editable?: boolean;
    images?: ImageSource | null;
    onchange: (body: Body) => void;
    /** Se quieren poner imágenes dentro del texto. Sin esto, la barra no lo ofrece. */
    onimages?: (files: File[]) => void;
  };
  let { html, originals = [], label, placeholder = '', editable = true, images = null, onchange, onimages }: Props = $props();

  let host = $state<HTMLDivElement>();
  let picker = $state<HTMLInputElement>();
  let linkInput = $state<HTMLInputElement>();
  let editor: Editor | null = null;
  const NOTHING = { bold: false, italic: false, underline: false, bulletList: false, orderedList: false, blockquote: false, link: false, empty: false };
  let on = $state({ ...NOTHING });
  /** Dirección del enlace que se está escribiendo; nulo si la casilla no está a la vista. */
  let link = $state<string | null>(null);

  const mac = /Mac|iPhone|iPad/.test(navigator.platform);
  const cmd = (k: string) => (mac ? `⌘${k}` : `Ctrl ${k}`);

  function look(e: Editor) {
    const doc = e.state.doc;
    let written = false;
    doc.forEach((n) => {
      if (n.type.name !== 'signature' && (n.content.size > 0 || n.type.name !== 'paragraph')) written = true;
    });
    const next = { ...NOTHING, empty: !written };
    for (const k of ['bold', 'italic', 'underline', 'bulletList', 'orderedList', 'blockquote', 'link'] as const) next[k] = e.isActive(k);
    on = next;
  }

  onMount(() => {
    const e = new Editor({
      element: host,
      extensions: extensions(images),
      content: untrack(() => fromHtml(html, originals)),
      editable,
      editorProps: {
        attributes: { role: 'textbox', 'aria-multiline': 'true', 'aria-label': label, spellcheck: 'true' },
        // Los ficheros sueltos los recoge la zona de soltar de la lectura.
        handleDrop: (_v, ev) => !!(ev as DragEvent).dataTransfer?.types.includes('Files'),
      },
      onUpdate: ({ editor: x }) => onchange(toBody(x.state.doc)),
      // Perder el foco también llega como un cambio, y a veces mientras se quita el editor de la página.
      onTransaction: ({ editor: x, transaction: t }) => {
        if (t.docChanged || t.selectionSet || t.storedMarksSet) look(x);
      },
    });
    editor = e;
    look(e);
    return () => {
      editor = null;
      e.destroy();
    };
  });

  $effect(() => {
    const can = editable;
    if (editor && editor.isEditable !== can) editor.setEditable(can, false);
  });

  export function focus() {
    editor?.commands.focus('start', { scrollIntoView: false });
  }
  export function insertImage(cid: string, alt: string, width: number) {
    editor?.chain().focus().insertContent({ type: 'image', attrs: { src: `cid:${cid}`, alt, width } }).run();
  }
  export function removeImage(cid: string) {
    if (!editor) return;
    const found: number[] = [];
    editor.state.doc.descendants((n, at) => {
      if (n.type.name === 'image' && n.attrs.src === `cid:${cid}`) found.push(at);
    });
    const tr = editor.state.tr;
    for (const at of found.reverse()) tr.delete(at, at + 1);
    editor.view.dispatch(tr);
  }
  /**
   * Dónde acaba lo que ha escrito el usuario: en la firma o, si no la hay, en la cita y las líneas que la presentan
   * («El lunes, Bea escribió:»), que son los párrafos con texto pegados a ella.
   */
  function ownEnd(): number {
    if (!editor) return 0;
    const nodes: { name: string; at: number; empty: boolean }[] = [];
    editor.state.doc.forEach((n, at) => nodes.push({ name: n.type.name, at, empty: n.content.size === 0 }));
    const signature = nodes.find((n) => n.name === 'signature');
    if (signature) return signature.at;
    let i = nodes.findIndex((n) => n.name === 'original' || n.name === 'blockquote');
    if (i < 0) return editor.state.doc.content.size;
    while (i > 0 && nodes[i - 1]?.name === 'paragraph' && !nodes[i - 1]?.empty) i--;
    return nodes[i]?.at ?? 0;
  }
  /** Lo que ha escrito el usuario: sin la firma ni los mensajes citados. */
  export function ownText(): string {
    return editor?.state.doc.textBetween(0, ownEnd(), '\n').trim() ?? '';
  }
  /** Cambia lo escrito por el usuario por ese texto, un párrafo por línea. La firma y lo citado no se tocan. */
  export function replaceOwn(text: string) {
    if (!editor) return;
    const lines = text.replace(/\r\n?/g, '\n').split('\n');
    const content = lines.map((l) => ({ type: 'paragraph', content: l ? [{ type: 'text', text: l }] : [] }));
    editor.chain().insertContentAt({ from: 0, to: ownEnd() }, content).focus().run();
  }
  /** Cambia la firma por otra; si no había, la pone antes de la cita o al final. */
  export function setSignature(signature: string) {
    if (!editor) return;
    const { doc } = editor.state;
    const next = signature ? (fromHtml(`<div data-cuelebre-signature="1">${signature}</div>`, []).content ?? []) : [];
    let range: { from: number; to: number } | null = null;
    let quote: number | null = null;
    doc.forEach((n, at) => {
      if (n.type.name === 'signature') range ??= { from: at, to: at + n.nodeSize };
      if (n.type.name === 'original') quote ??= at;
    });
    if (range && !next.length) editor.commands.deleteRange(range);
    else if (next.length) editor.commands.insertContentAt(range ?? quote ?? doc.content.size, next, { updateSelection: false });
  }

  function openLink() {
    if (link !== null) return closeLink();
    link = String(editor?.getAttributes('link').href ?? '');
    queueMicrotask(() => linkInput?.select());
  }
  function closeLink() {
    link = null;
    editor?.commands.focus();
  }
  function applyLink() {
    const raw = (link ?? '').trim();
    link = null;
    if (!editor) return;
    const chain = editor.chain().focus().extendMarkRange('link');
    if (!raw) return void chain.unsetLink().run();
    const href = /^[a-z][a-z0-9+.-]*:/i.test(raw) ? raw : /^[^\s@/]+@[^\s@/]+$/.test(raw) ? `mailto:${raw}` : `https://${raw}`;
    if (editor.state.selection.empty && !on.link) editor.chain().focus().insertContent({ type: 'text', text: raw, marks: [{ type: 'link', attrs: { href } }] }).run();
    else chain.setLink({ href }).run();
  }
  function onLinkKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.metaKey && !e.ctrlKey) {
      e.preventDefault();
      e.stopPropagation();
      applyLink();
    } else if (e.key === 'Escape') {
      e.stopPropagation();
      closeLink();
    }
  }
  function onPick() {
    onimages?.([...(picker?.files ?? [])]);
    if (picker) picker.value = '';
  }
  /** Las flechas recorren la barra, que cuenta como una sola parada del tabulador. */
  function onBarKey(e: KeyboardEvent) {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    const all = [...(e.currentTarget as HTMLElement).querySelectorAll('button')];
    const i = all.indexOf(e.target as HTMLButtonElement);
    if (i === -1) return;
    e.preventDefault();
    e.stopPropagation();
    all[(i + (e.key === 'ArrowRight' ? 1 : all.length - 1)) % all.length]?.focus();
  }
</script>

{#snippet tool(icon: string, name: string, hint: string, pressed: boolean | null, run: () => void, first = false)}
  <button type="button" class="ib" disabled={!editable} aria-label={name} title={hint ? `${name} (${hint})` : name} aria-pressed={pressed ?? undefined} tabindex={first ? 0 : -1} onmousedown={(e) => e.preventDefault()} onclick={run}><Icon name={icon} size={15} /></button>
{/snippet}

<div class="rt">
  <!-- svelte-ignore a11y_interactive_supports_focus -->
  <div class="bar" role="toolbar" aria-label="Formato del texto" onkeydown={onBarKey}>
    {@render tool('bold', 'Negrita', cmd('B'), on.bold, () => editor?.chain().focus().toggleBold().run(), true)}
    {@render tool('italic', 'Cursiva', cmd('I'), on.italic, () => editor?.chain().focus().toggleItalic().run())}
    {@render tool('underline', 'Subrayado', cmd('U'), on.underline, () => editor?.chain().focus().toggleUnderline().run())}
    <span class="sep"></span>
    {@render tool('bullets', 'Lista', '', on.bulletList, () => editor?.chain().focus().toggleBulletList().run())}
    {@render tool('numbers', 'Lista numerada', '', on.orderedList, () => editor?.chain().focus().toggleOrderedList().run())}
    {@render tool('quote', 'Cita', '', on.blockquote, () => editor?.chain().focus().toggleBlockquote().run())}
    <span class="sep"></span>
    {@render tool('link', 'Enlace', '', on.link || link !== null, openLink)}
    {#if onimages}{@render tool('image', 'Imagen dentro del texto', '', null, () => picker?.click())}{/if}
    {@render tool('clear', 'Quitar el formato', '', null, () => editor?.chain().focus().unsetAllMarks().clearNodes().run())}
    {#if link !== null}
      <span class="linkbox">
        <input bind:this={linkInput} bind:value={link} type="text" aria-label="Dirección del enlace" placeholder="Dirección del enlace" autocomplete="off" spellcheck="false" onkeydown={onLinkKey} />
        <button type="button" class="btn sm" onclick={applyLink}>{link.trim() || !on.link ? 'Poner enlace' : 'Quitar enlace'}</button>
      </span>
    {/if}
  </div>
  {#if onimages}<input bind:this={picker} type="file" accept="image/png,image/jpeg,image/gif,image/webp" multiple hidden onchange={onPick} />{/if}
  <div class="doc" class:blank={on.empty} data-placeholder={placeholder} bind:this={host}></div>
</div>

<style>
  .rt {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  .bar {
    position: sticky;
    top: 0;
    z-index: 2;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 1px;
    margin: 0 -6px;
    padding: 5px 0;
    background: var(--bg2);
  }
  .bar .ib {
    width: 28px;
    height: 26px;
  }
  .sep {
    width: 1px;
    height: 16px;
    margin: 0 5px;
    background: var(--line2);
  }
  .linkbox {
    display: flex;
    gap: 6px;
    flex: 1;
    min-width: 220px;
    margin-left: 6px;
  }
  .linkbox input {
    flex: 1;
    min-width: 0;
    padding: 3px 8px;
    border: 1px solid var(--line);
    border-radius: var(--r1);
    background: var(--bg2);
    outline: 0;
  }
  .linkbox input:focus {
    border-color: var(--acc);
  }
  .doc {
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: inherit;
    font-size: 14.5px;
    line-height: 1.6;
  }
  .doc.blank::before {
    content: attr(data-placeholder);
    position: absolute;
    top: 6px;
    color: var(--mut);
    pointer-events: none;
  }
  .doc :global(.tiptap) {
    flex: 1;
    padding: 6px 0;
    outline: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-variant-ligatures: none;
  }
  .doc :global(:is(ul, ol)) {
    margin: 0;
    padding-left: 24px;
  }
  .doc :global(blockquote) {
    margin: 0;
    padding-left: 12px;
    border-left: 3px solid var(--line);
    color: var(--ink2);
  }
  .doc :global(:is(h1, h2, h3)) {
    font: 600 18px/1.4 var(--ui);
  }
  .doc :global(h1) {
    font-size: 21px;
  }
  .doc :global(h3) {
    font-size: 16px;
  }
  .doc :global(pre) {
    margin: 0;
    padding: 8px 10px;
    border-radius: var(--r1);
    background: var(--bg3);
    white-space: pre-wrap;
  }
  .doc :global(pre code) {
    padding: 0;
    background: none;
  }
  .doc :global(hr) {
    border: 0;
    border-top: 1px solid var(--line);
    margin: 10px 0;
  }
  .doc :global(a) {
    color: var(--acc-text);
    text-underline-offset: 2px;
    cursor: text;
  }
  .doc :global([data-cuelebre-signature]) {
    color: var(--ink2);
  }
  .doc :global(.rt-img) {
    display: inline-block;
    max-width: 100%;
    vertical-align: bottom;
  }
  .doc :global(.rt-img img) {
    display: block;
    max-width: 100%;
    height: auto;
    border-radius: 2px;
  }
  .doc :global(.rt-img.remote) {
    padding: 1px 8px;
    border: 1px dashed var(--line);
    border-radius: var(--r1);
    color: var(--mut);
    font-size: 12.5px;
  }
  .doc :global(.ProseMirror-selectednode:is(.rt-img, .rt-original)) {
    outline: 2px solid var(--acc);
    outline-offset: 2px;
  }
  .doc :global(.rt-original) {
    margin: 8px 0;
    border: 1px solid var(--line2);
    border-radius: var(--r2);
    overflow: hidden;
    white-space: normal;
    user-select: none;
  }
  .doc :global(.rt-bar) {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 4px 6px 4px 12px;
    font-size: 12.5px;
    color: var(--mut);
    background: var(--bg1);
  }
  .doc :global(.rt-bar span) {
    margin-right: auto;
  }
  .doc :global(.rt-bar button) {
    padding: 2px 7px;
    color: var(--ink2);
  }
  .doc :global(.rt-bar button:hover) {
    background: var(--bg3);
    color: var(--ink);
  }
  .doc :global(.rt-original iframe) {
    display: block;
    width: 100%;
    border: 0;
    background: #fff;
  }
  .doc :global(.ProseMirror-gapcursor) {
    position: relative;
  }
  .doc :global(.ProseMirror-gapcursor::after) {
    content: '';
    position: absolute;
    top: -2px;
    width: 18px;
    border-top: 1px solid var(--ink);
  }
  :global(:root[data-density='compacta']) .doc {
    font-size: 14px;
    line-height: 1.5;
  }
</style>
