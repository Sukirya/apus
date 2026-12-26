import { For, Image, Text, View, copyText, signal } from '@apus/runtime';
import { pressHandlers } from '@apus/base/utils';
import type { StyleObject } from '@apus/runtime';
import type { Artifact, RichBlock, Span } from './markdown';
import { linesForCode, rowsForTable } from './markdown';

export interface RichProps {
  blocks: readonly RichBlock[];
  onLink?: (url: string) => void;
  onTask?: (id: string, checked: boolean) => void;
  resolveImage?: (src: string) => string | undefined;
  renderArtifact?: (artifact: Readonly<Artifact>) => number | undefined;
  renderers?: ReadonlyMap<string, (data: unknown) => number>;
}

const row = { 'flex-direction':'row', 'align-items':'center', 'flex-wrap':'wrap' };
const mono = { 'font-family':'monospace' };
const label = (children: string, style: StyleObject = {}) => Text({children, style});

function formula(source: string) {
  const tokens = source.match(/\\frac\{[^{}]*\}\{[^{}]*\}|\\sqrt\{[^{}]*\}|[_^](?:\{[^{}]*\}|.)|\\[a-z]+|./gu) ?? [];
  const symbols = new Map([['\\sum','∑'],['\\int','∫'],['\\pi','π'],['\\times','×'],['\\alpha','α']]);
  return View({style:row, 'aria-label':source, children:tokens.map(token => {
    const frac = /^\\frac\{(.*)\}\{(.*)\}$/.exec(token);
    if (frac) return View({style:{width:Math.max(frac[1].length,frac[2].length)*10+8,'align-items':'center'}, children:[
      label(frac[1]), View({style:{height:1, background:'#475569', width:'100%'}}), label(frac[2]),
    ]});
    if (token.startsWith('\\sqrt{')) return label('√(' + token.slice(6,-1) + ')');
    if (/^[_^]./.test(token)) return label(token.slice(1).replace(/[{}]/g,''), {
      'font-size':11, [token[0] === '^' ? 'margin-bottom' : 'margin-top']:9,
    });
    return label(symbols.get(token) ?? token);
  })});
}

function spans(read: () => Span[], props: RichProps) {
  return For<Span>({get each(){ return read(); }, style:row,
    key:(s,i) => i + s.kind + (s.kind === 'math' ? s.text : ''),
    children(s) {
      const kind = s().kind;
      if (kind === 'math') return formula(s().text);
      const style = {bold:{'font-weight':700}, italic:{'font-style':'italic'}, strike:{color:'#707784'},
        code:{...mono,background:'#e2e8f0'}, link:{color:'#155acb'}, text:{}}[kind];
      const text = Text({style, get children(){return s().text;}});
      if (kind === 'link') return View({role:'link', focusable:true, ...pressHandlers(()=>false,()=>props.onLink?.(s().href!)), children:text});
      if (kind === 'strike') return View({children:[text,View({style:{position:'absolute', top:9, height:1, width:'100%', background:'#707784'}})]});
      return text;
    },
  });
}

function codeLine(line: string) {
  const parts = line.split(/(\b(?:const|let|fn|function|async|await|return|if|else|true|false|def|class|import|from|\d+)\b|"[^"\n]*")/g);
  return View({style:{...row,'min-height':18}, children:parts.map((part,i) =>
    label(part,{...mono,color:i%2 ? '#7042ac' : '#253450'}))});
}

function renderBlock(read: () => RichBlock, props: RichProps): number {
  const b = read();
  switch (b.kind) {
    case 'paragraph': return spans(() => (read() as typeof b).spans, props);
    case 'task': {
      const checked = signal(b.checked);
      return View({style:row, role:'checkbox', focusable:true, get 'aria-checked'(){return checked();},
        ...pressHandlers(()=>false,()=>{ checked.set(!checked()); props.onTask?.(b.id,checked()); }),
        children:[Text({get children(){return checked() ? '[x] ' : '[ ] ';}}), spans(() => (read() as typeof b).spans,props)]});
    }
    case 'image': {
      const src = props.resolveImage?.(b.src);
      return src ? Image({src,'aria-label':b.alt,style:{height:160,'object-fit':'contain'}}) : label(b.alt);
    }
    case 'code': return View({style:{padding:10,background:'#eef2f7','border-radius':6},children:[
      View({style:{...row,gap:14,'justify-content':'space-between'},children:[label(b.language,mono),
        View({role:'button',focusable:true,...pressHandlers(()=>false,()=>copyText((read() as typeof b).text)), children:label('Copy',{color:'#155acb'})})]}),
      For<string[]>({deferMount:true, get each(){return linesForCode(read() as typeof b);}, key:(_,i)=>i,
        children:page=>For<string>({get each(){return page();}, key:(line,i)=>i+':'+line, children:line=>codeLine(line())})}),
    ]});
    case 'table': return For<Span[][][]>({deferMount:true, get each(){return rowsForTable(read() as typeof b);}, key:(_,i)=>i,
      children:(page,index)=>For<Span[][]>({get each(){return page();}, key:(cells,i)=>i+':'+cells.length,
        children:(cells,i)=>View({style:{'flex-direction':'row',background:index() || i() ? '#ffffff':'#e2e8f0'},
          children:cells().map((_,column)=>View({style:{width:100,padding:5},children:spans(()=>cells()[column],props)}))})}),
    });
    case 'bars': {
      const max = b.values.reduce((n,v)=>Math.max(n,v.value),1);
      return View({children:b.values.map(v=>View({style:{...row,gap:8},children:[label(v.label),
        View({style:{height:10,width:180*Math.max(0,v.value)/max,background:'#0e8879'}}),label(String(v.value))]}))});
    }
    case 'artifact': return props.renderArtifact?.(b) ?? label(b.source, mono);
    case 'tool': return props.renderers?.get(b.name)?.(b.data) ?? label(b.name);
  }
}

export function RichContent(props: RichProps) {
  const tools = new WeakMap<RichBlock, number>();
  let sequence = 0;
  function toolKey(block: RichBlock) {
    if (!tools.has(block)) tools.set(block, ++sequence);
    return tools.get(block);
  }
  return For<RichBlock>({deferMount:true, get each(){return props.blocks;},style:{gap:8},
    key:b=>JSON.stringify([b.id,b.kind,b.kind==='code' ? b.language : b.kind==='task' ? b.checked :
      b.kind==='tool' || b.kind==='artifact' ? toolKey(b) : b.kind==='image' || b.kind==='bars' ? b : null]),
    children:read=>renderBlock(read,props),
  });
}
