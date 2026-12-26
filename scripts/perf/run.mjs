import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { markdownStream, parseMarkdown } from '../../packages/apus-chat/src/markdown.ts';
import { mount, Text, VirtualFor } from '../../packages/apus-runtime/src/runtime.js';

const rows = Array.from({ length: 10_000 }, (_, i) => i);
const positions = [...rows.slice(1, 201), 5000, 4980, 0, 9980];

function virtualList() {
  const active = new Set();
  let handler, dispose, created = 0, ops = 0, peakRows = 0, lastItem;
  globalThis.__apus_commit = batch => {
    ops += batch.length;
    for (const op of batch) {
      if (op.op === 'setEvent' && op.event === 'scroll') handler = op.handler;
      if (op.op === 'remove') active.delete(op.id);
    }
    peakRows = Math.max(peakRows, active.size);
  };
  try {
    const start = performance.now();
    dispose = mount(() => VirtualFor({
      each: rows, itemHeight: 20, viewportHeight: 400, overscan: 0,
      children(item) {
        created++;
        lastItem = item();
        const id = Text({ children: lastItem });
        active.add(id);
        return id;
      },
    }));
    assert.equal(created, 20, 'initial viewport');
    let previous = 0;
    for (const first of positions) {
      const before = created;
      globalThis.__apus_dispatch(handler, { scrollY: first * 20, viewportHeight: 400, scrollHeight: 200000 });
      assert.equal(active.size, 20, 'live rows at ' + first);
      assert.equal(created - before, Math.min(20, Math.abs(first - previous)), 'row reuse at ' + first);
      previous = first;
      assert.equal(lastItem, first + 19, 'viewport end');
    }
    const ms = performance.now() - start;
    assert.ok(ops <= 6500, 'excessive list operations: ' + ops);
    assert.equal(peakRows, 20);
    return { ms, items: rows.length, scrolls: positions.length, peakRows, created, lastItem, ops };
  } finally {
    dispose?.();
    delete globalThis.__apus_commit;
  }
}

const section = ['**title** and *text* [link](url) $x$', '- [x] done', '![alt](file)',
  '```ts', 'const x = 42;', '```', '| A | B |', '| --- | --- |', '| 1 | 2 |', '', ''].join('\r\n');
const source = section.repeat(100);
const chunks = source.match(/[\s\S]{1,11}/g);

function markdown(expected) {
  const start = performance.now();
  const append = markdownStream();
  let blocks = [], reused = 0;
  for (const chunk of chunks) {
    const next = append(chunk);
    if (blocks.length > 2) {
      const index = blocks.length - 3;
      if (blocks[index] === next[index]) reused++;
      else assert.fail('completed block replaced at ' + index);
    }
    blocks = next;
  }
  const ms = performance.now() - start;
  assert.deepEqual(blocks, expected);
  assert.equal(blocks.length, 500);
  assert.ok(reused > 1100, 'insufficient completed block reuse');
  assert.deepEqual(blocks.slice(0, 5).map(b => b.kind), ['paragraph', 'task', 'image', 'code', 'table']);
  return { ms, chunks: chunks.length, blocks: blocks.length, reused };
}

function measure(workload) {
  for (let i = 0; i < 5; i++) workload();
  const samplesMs = [];
  let metrics;
  for (let i = 0; i < 9; i++) {
    let total = 0;
    for (let j = 0; j < 5; j++) {
      const { ms, ...counts } = workload();
      metrics ??= counts;
      assert.deepEqual(counts, metrics);
      total += ms;
    }
    samplesMs.push(total / 5);
  }
  return { ...metrics, samplesMs, medianMs: samplesMs.toSorted((a, b) => a - b)[4] };
}

const report = { version: 1, node: process.version, platform: process.platform, arch: process.arch };
let out;
try {
  const { values } = parseArgs({ options: {
    baseline: { type: 'string' }, out: { type: 'string' }, 'max-regression-pct': { type: 'string' },
  } });
  out = values.out;
  const raw = values['max-regression-pct'] ?? '30';
  const limit = Number(raw);
  assert.ok(raw.trim() && Number.isFinite(limit) && limit >= 0, 'invalid --max-regression-pct');
  assert.ok(values.baseline || values['max-regression-pct'] === undefined, 'threshold requires --baseline');
  report.results = { virtualList: measure(virtualList) };
  const expected = parseMarkdown(source);
  report.results.markdown = measure(() => markdown(expected));
  report.ok = true;
  if (values.baseline !== undefined) {
    const baseline = JSON.parse(readFileSync(values.baseline, 'utf8'));
    assert.ok(baseline?.version === report.version && baseline.ok === true, 'incompatible baseline');
    for (const key of ['platform', 'arch', 'node']) {
      assert.equal(baseline[key], report[key], 'incompatible baseline ' + key);
    }
    report.maxRegressionPct = limit;
    report.comparison = {};
    for (const [name, current] of Object.entries(report.results)) {
      const previous = baseline.results?.[name];
      const baselineMs = previous?.medianMs;
      assert.ok(Number.isFinite(baselineMs) && baselineMs > 0, 'invalid baseline for ' + name);
      const inputs = name === 'virtualList' ? ['items', 'scrolls'] : ['chunks'];
      for (const key of inputs) assert.equal(previous[key], current[key], 'incompatible baseline ' + key);
      const deltaPct = (current.medianMs / baselineMs - 1) * 100;
      const regressed = current.medianMs > baselineMs * (1 + limit / 100);
      report.comparison[name] = { baselineMs, deltaPct, regressed };
      if (regressed) report.ok = false;
    }
  }
} catch (error) {
  report.ok = false;
  report.error = error.message;
}
if (out !== undefined) {
  try {
    writeFileSync(out, JSON.stringify(report, null, 2), { flag: 'wx' });
  } catch (error) {
    report.ok = false;
    report.outputError = error.message;
  }
}
console.log(JSON.stringify(report, null, 2));
if (!report.ok) process.exitCode = 1;
