// Lo justo de Markdown para leer lo que responde un modelo: párrafos, títulos, listas, negrita, cursiva
// y código. Devuelve piezas, no HTML: quien las pinta crea los elementos, así que el texto nunca se
// interpreta como marcado.

export type Inline = { kind: 'text' | 'strong' | 'em' | 'code'; text: string };
export type Block =
  | { kind: 'p'; parts: Inline[] }
  | { kind: 'h'; parts: Inline[] }
  | { kind: 'ul' | 'ol'; items: Inline[][] }
  | { kind: 'pre'; text: string };

const INLINE = /`([^`\n]+)`|\*\*(\S(?:[^*\n]*?\S)?)\*\*|(?<![\w*])\*(\S(?:[^*\n]*?\S)?)\*(?![\w*])/g;

export function inline(text: string): Inline[] {
  const out: Inline[] = [];
  let last = 0;
  for (const m of text.matchAll(INLINE)) {
    if (m.index > last) out.push({ kind: 'text', text: text.slice(last, m.index) });
    if (m[1] !== undefined) out.push({ kind: 'code', text: m[1] });
    else if (m[2] !== undefined) out.push({ kind: 'strong', text: m[2] });
    else out.push({ kind: 'em', text: m[3]! });
    last = m.index + m[0].length;
  }
  if (last < text.length) out.push({ kind: 'text', text: text.slice(last) });
  return out;
}

const BULLET = /^\s*[-*•]\s+(.*)$/;
const NUMBER = /^\s*\d+[.)]\s+(.*)$/;
const TITLE = /^#{1,6}\s+(.*?)\s*#*$/;

export function markdown(text: string): Block[] {
  const blocks: Block[] = [];
  const lines = text.replace(/\r/g, '').split('\n');
  let para: string[] = [];
  const flush = () => {
    if (para.length) blocks.push({ kind: 'p', parts: inline(para.join('\n')) });
    para = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    if (/^\s*```/.test(line)) {
      flush();
      const code: string[] = [];
      // Si el modelo va por la mitad, el bloque llega sin cerrar: se pinta lo que haya.
      while (++i < lines.length && !/^\s*```/.test(lines[i]!)) code.push(lines[i]!);
      blocks.push({ kind: 'pre', text: code.join('\n') });
      continue;
    }
    const title = TITLE.exec(line);
    const bullet = BULLET.exec(line);
    const number = NUMBER.exec(line);
    if (!line.trim()) flush();
    else if (title) {
      flush();
      blocks.push({ kind: 'h', parts: inline(title[1]!) });
    } else if (bullet || number) {
      flush();
      const kind = bullet ? 'ul' : 'ol';
      const item = inline((bullet ?? number)![1]!);
      const last = blocks.at(-1);
      if (last?.kind === kind) last.items.push(item);
      else blocks.push({ kind, items: [item] });
    } else {
      const last = blocks.at(-1);
      // Una línea sangrada tras un punto de lista sigue ese punto.
      if (!para.length && /^\s{2,}\S/.test(line) && (last?.kind === 'ul' || last?.kind === 'ol') && lines[i - 1]?.trim()) last.items.at(-1)!.push({ kind: 'text', text: ` ${line.trim()}` });
      else para.push(line);
    }
  }
  flush();
  return blocks;
}
