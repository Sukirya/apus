import assert from 'node:assert/strict';
import { rowsForTable, linesForCode, markdownStream, parseMarkdown } from '../../apus-chat/src/markdown.ts';
import { batch, createRoot, desktop, For, VirtualFor, Text, mount, signal } from './runtime.js';
const ops = [], rows = [];
globalThis.__apus_commit = batch => ops.push(...batch);
const deferred = signal(['first']);
const observed = [];
batch(() => {
  const render = item => { observed.push(item()); return Text({children:item()}); };
  createRoot(dispose => {
    For({each:['disposed'], deferMount:true, children:render});
    dispose();
  });
  For({each:['sync'], children:render});
  For({get each(){return deferred();}, deferMount:true, children:render});
  deferred.set(['last']);
  assert.deepEqual(observed, ['sync']);
});
assert.deepEqual(observed, ['sync', 'last']);
ops.length = 0;
const items = signal(Array.from({length: 5000}, (_, i) => i));
const dispose = mount(() => VirtualFor({each: items, itemHeight: 20, overscan: 0,
  initialScrollY: 401, viewportHeight: 60,
  children(item) { rows.push(item()); return Text({children: item()}); }
}));
assert.deepEqual(rows.slice(0,5), [20,21,22,23]);
assert.ok(ops.some(op => op.op === 'setScrollY' && op.y === 401));
assert.ok(ops.some(op => op.decls?.some(([k,v]) => k === 'padding-top' && v === '400px')));
items.set([-2,-1, ...items()]);
assert.ok(ops.some(op => op.op === 'setScrollY' && op.y === 441));
assert.deepEqual(rows, [20,21,22,23]);
dispose();

const source = [
  '**title** and *em* ~~old~~ [link](https://example.org) $x^2$',
  '- [x] checked', '![alt](file)', '```ts', 'const text = "??";', '```',
  '| A | B |', '| --- | --- |', '| 1 | 2 |', '', 'end',
].join('\r\n');
const expected = parseMarkdown(source);
assert.deepEqual(expected.map(b => b.kind), ['paragraph','task','image','code','table','paragraph']);
const stream = markdownStream();
let blocks = stream('');
for (const c of source) blocks = stream(c);
assert.deepEqual(blocks, expected);
assert.equal(stream('!')[0], blocks[0]);

const fence = markdownStream();
const prefix = Array.from({length:31}, (_, i) => 'line ' + i + '\n').join('');
const [partial] = fence('\x60\x60\x60ts\r\n' + prefix + 'in');
const [full] = fence('itial\r\nnext');
const [closed] = fence(' line\n\x60\x60\x60');
assert.equal(partial.text, prefix + 'in');
assert.equal(full.text, prefix + 'initial\nnext');
assert.equal(closed.text, prefix + 'initial\nnext line');
assert.equal(linesForCode(full)[0], linesForCode(closed)[0]);
assert.equal(linesForCode(partial)[0][31], 'in');
assert.deepEqual(fence('\nmore')[0], closed);
assert.equal(linesForCode({...closed}).flat().join('\n'), closed.text);

const table = markdownStream();
const header = 'A|B\n---|---\n';
const body = Array.from({length: 30}, (_, i) => i+'|value\n').join('');
const [early] = table(header + body + '30|in');
const [later] = table('itial\n31|final');
const [finished, after] = table('\nnext');
assert.equal(early.rows[31][1][0].text, 'in');
assert.equal(later.rows[31][1][0].text, 'initial');
assert.equal(rowsForTable(later)[0], rowsForTable(finished)[0]);
assert.equal(finished.rows.length, 33);
assert.deepEqual(rowsForTable({...finished}).flat(), finished.rows);
assert.equal(after.spans[0].text, 'next');
assert.deepEqual(table('!')[0], finished);

rows.length = 0;
const heights = signal([10, 30, 15, 20]);
const release = mount(() => VirtualFor({each:[0,1,2,3], itemHeight:20, heightFor:i=>heights()[i],
  viewportHeight:30, overscan:0, scrollStick:'bottom',
  children(item) { rows.push(item()); return Text({children:item()}); }
}));
assert.deepEqual(rows, [2,3]);
const before = ops.length;
heights.set([10,30,15,45]);
assert.equal(ops.slice(before).filter(op => op.op === 'remove').length, 1);
assert.ok(ops.slice(before).some(op => op.decls?.some(([k,v]) => k === 'padding-top' && v === '55px')));
release();
delete globalThis.__apus_commit;

let stored;
globalThis.__apus_desktop = (id,method,path,extra) => {
  if (method === 'writeBytes') stored = extra;
  globalThis.__apus_desktop_result(id, null, method === 'readBytes' ? stored : null);
};
const bytes = new Uint8Array([0, 15, 16, 128, 255]);
await desktop.writeBytes('data', bytes);
assert.equal(stored, '000f1080ff');
assert.deepEqual(await desktop.readBytes('data'), bytes);
assert.equal(await desktop.kvGet('missing'), null);
delete globalThis.__apus_desktop;

globalThis.__apus_transactional = true;
globalThis.__apus_commit = batch => ops.push(...batch);
const tx = await import('./runtime.js?transactional');
ops.length = 0;
const history = tx.signal([1,2,3,4,5]);
const stop = tx.mount(() => tx.VirtualFor({each:history, itemHeight:20, viewportHeight:40,
  initialScrollY:20, measureItems:true, overscan:1, children:item=>tx.Text({children:item()})}));
globalThis.__apus_finish_bridge(true);
const resize = ops.filter(op=>op.event==='resize').at(1);
function measure() {
  ops.length = 0;
  globalThis.__apus_dispatch(resize.handler, {height:30});
  assert.ok(ops.some(op => op.op === 'setScrollY' && op.y === 30));
  assert.ok(ops.some(op => op.decls?.some(([k,v]) => k === 'height' && v === '110px')));
}
measure();
globalThis.__apus_finish_bridge(false);
measure();
globalThis.__apus_finish_bridge(true);
stop();
globalThis.__apus_finish_bridge(true);
