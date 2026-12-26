export type Span = { kind: 'text' | 'bold' | 'italic' | 'strike' | 'code' | 'math' | 'link', text: string, href?: string };
export type Artifact = { kind: 'artifact', id: string, mimeType: string, source: string };
export type RichBlock = Artifact | ({ id: string } & (
  | { kind: 'paragraph', spans: Span[] }
  | { kind: 'image', src: string, alt: string }
  | { kind: 'code', language: string, text: string }
  | { kind: 'task', checked: boolean, spans: Span[] }
  | { kind: 'table', rows: Span[][][] }
  | { kind: 'bars', values: { label: string, value: number }[] }
  | { kind: 'tool', name: string, data: unknown }
));

export function inline(source: string): Span[] {
  const spans: Span[] = [];
  const pattern = /\x60([^\x60\n]+)\x60|\*\*([^*\n]+)\*\*|\*([^*\n]+)\*|~~([^~\n]+)~~|\[([^\]\n]+)\]\(([^)\n]+)\)|\$([^$\n]+)\$/g;
  let start = 0;
  for (const m of source.matchAll(pattern)) {
    if (m.index > start) spans.push({kind:'text', text:source.slice(start, m.index)});
    if (m[1]) spans.push({kind:'code', text:m[1]});
    else if (m[2]) spans.push({kind:'bold', text:m[2]});
    else if (m[3]) spans.push({kind:'italic', text:m[3]});
    else if (m[4]) spans.push({kind:'strike', text:m[4]});
    else if (m[5]) spans.push({kind:'link', text:m[5], href:m[6]});
    else spans.push({kind:'math', text:m[7]});
    start = m.index + m[0].length;
  }
  if (start < source.length) spans.push({kind:'text', text:source.slice(start)});
  return spans;
}

function cells(line: string) {
  return line.trim().replace(/^\||\|$/g, '').split('|').map(s => s.trim());
}

type Fence = {kind:'code', id:string, language:string, pages:string[][]};
type CodeBlock = Extract<RichBlock, {kind:'code'}>;
const codePages = new WeakMap<CodeBlock, string[][]>();
const pageSize = 32;

export function linesForCode(block: CodeBlock): string[][] {
  const cached = codePages.get(block);
  if (cached) return cached;
  return group(block.text.split('\n'));
}

type Row = Span[][];
type Table = {kind:'table', id:string, pages:Row[][]};
type TableBlock = Extract<RichBlock, {kind:'table'}>;
const tablePages = new WeakMap<TableBlock, Row[][]>();

export function rowsForTable(block: TableBlock): Row[][] {
  return tablePages.get(block) ?? group(block.rows);
}

function group<T>(items: T[]) {
  const pages: T[][] = [];
  for (let i = 0; i < items.length; i += pageSize) pages.push(items.slice(i, i + pageSize));
  return pages;
}

function appendLine<T>(pages: T[][], line: T) {
  const last = pages[pages.length - 1];
  if (!last || last.length === pageSize) pages.push([line]);
  else last.push(line);
}

function copyPages<T>(pages: T[][]) {
  const snapshot = pages.slice();
  const last = snapshot.length - 1;
  if (last >= 0 && snapshot[last].length < pageSize) snapshot[last] = snapshot[last].slice();
  return snapshot;
}

function tableSnapshot({id, pages}: Table, tail?: string): TableBlock {
  const snapshot = copyPages(pages);
  if (tail !== undefined) appendLine(snapshot, cells(tail).map(inline));
  let rows: Row[] | undefined;
  const block: TableBlock = {kind:'table', id, get rows() { return rows ??= snapshot.flat(); }};
  tablePages.set(block, snapshot);
  return block;
}

function codeSnapshot({id, language, pages}: Fence, tail?: string): CodeBlock {
  const snapshot = copyPages(pages);
  if (tail !== undefined || !snapshot.length) appendLine(snapshot, tail ?? '');
  const block: CodeBlock = {kind:'code', id, language,
    get text() { return snapshot.map(page => page.join('\n')).join('\n'); }};
  codePages.set(block, snapshot);
  return block;
}

type Open =
  | {kind:'header', id:string, line:string}
  | Table
  | Fence;

function consume(line: string, id: string, open: Open | undefined, out: RichBlock[]): Open | undefined {
  if (open?.kind === 'code') {
    if (/^\x60{3}\s*$/.test(line)) {
      out.push(codeSnapshot(open));
      return;
    }
    appendLine(open.pages, line);
    return open;
  }
  if (open?.kind === 'table') {
    if (line.includes('|')) {
      appendLine(open.pages, cells(line).map(inline));
      return open;
    }
    out.push(tableSnapshot(open));
  }
  if (open?.kind === 'header') {
    const columns = cells(line);
    if (line.includes('|') && columns.every(c => /^:?-{3,}:?$/.test(c)) && columns.length === cells(open.line).length) {
      return {id:open.id, kind:'table', pages:[[cells(open.line).map(inline)]]};
    }
    out.push({id:open.id, kind:'paragraph', spans:inline(open.line)});
  }
  if (!line.trim()) return;
  const fence = /^\x60{3}([^\x60]*)$/.exec(line);
  if (fence) return {id, kind:'code', language:fence[1].trim(), pages:[]};
  const task = /^[-*] \[([ xX])\] (.*)$/.exec(line);
  const image = /^!\[([^\]]*)\]\(([^)]+)\)$/.exec(line);
  if (task) out.push({id, kind:'task', checked:task[1] !== ' ', spans:inline(task[2])});
  else if (image) out.push({id, kind:'image', alt:image[1], src:image[2]});
  else if (line.includes('|')) return {id, kind:'header', line};
  else out.push({id, kind:'paragraph', spans:inline(line)});
}

export function markdownStream() {
  let tail = '', offset = 0;
  let open: Open | undefined;
  const done: RichBlock[] = [];
  return function append(chunk: string): readonly RichBlock[] {
    const lines = (tail + chunk).split('\n');
    tail = lines.pop()!;
    for (const line of lines) {
      open = consume(line.replace(/\r$/, ''), String(offset), open, done);
      offset += line.length + 1;
    }
    const snapshot = done.slice();
    if (open?.kind === 'code') {
      const line = tail.replace(/\r$/, '');
      const closing = /^\x60{3}\s*$/.test(line);
      snapshot.push(codeSnapshot(open, closing ? undefined : line));
      return snapshot;
    }
    const pending = tail.replace(/\r$/, '');
    if (open?.kind === 'table' && pending.includes('|')) {
      snapshot.push(tableSnapshot(open, pending));
      return snapshot;
    }
    const preview = consume(pending, String(offset), open, snapshot);
    if (preview?.kind === 'header') snapshot.push({id:preview.id, kind:'paragraph', spans:inline(preview.line)});
    else if (preview?.kind === 'code') snapshot.push(codeSnapshot(preview));
    else if (preview) snapshot.push(tableSnapshot(preview));
    return snapshot;
  };
}

export function parseMarkdown(text: string) {
  return markdownStream()(text);
}
