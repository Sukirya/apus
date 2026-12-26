import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { summary } from './native.mjs';

const stages = ['eventMs', 'layoutMs', 'listDiffMs', 'rasterAndDropMs', 'frameMs'];

export function parseRun(stdout) {
  const lines = stdout.trim().split(/\r?\n/);
  const references = lines.splice(0, 2);
  assert.equal(lines.length, 101);
  for (const line of references) assert.match(line, /^reference 481 [1-9]\d*$/);
  assert.notEqual(references[0], references[1]);
  const framesNs = lines.map(line => JSON.parse(line));
  for (const row of framesNs) {
    assert.ok(Array.isArray(row) && row.length === stages.length && row.every(x => Number.isSafeInteger(x) && x > 0));
    assert.equal(row[4], row[0] + row[1] + row[2] + row[3]);
  }
  const timings = Object.fromEntries(stages.map((name, i) => [name, summary(framesNs.map(f => f[i] / 1e6))]));
  return { references, timings, framesNs };
}

function compare(a, b) {
  const delta = b.median - a.median;
  const spread = Math.max(a.max - a.min, b.max - b.min);
  return { A: a, B: b, deltaPct: 100 * delta / a.median, spread,
    verdict: Math.abs(delta) <= spread ? 'no measurable difference' : delta < 0 ? 'faster' : 'slower' };
}

function main(paths) {
  assert.equal(paths.length, 2, 'expected A and B release executables');
  const [A, B] = paths.map(path => resolve(path));
  assert.notEqual(A, B);
  const runs = [];
  for (let round = 1; round <= 5; round++) {
    for (const [side, path] of Object.entries({ A, B })) {
      const run = parseRun(execFileSync(path, [], { encoding: 'utf8', windowsHide: true }));
      if (runs.length) assert.deepEqual(run.references, runs[0].references, 'rendered output differs');
      runs.push({ round, side, ...run });
    }
  }
  const metrics = {};
  for (const name of stages) {
    const aggregate = side => summary(runs.filter(r => r.side === side).map(r => r.timings[name].median));
    metrics[name] = compare(aggregate('A'), aggregate('B'));
  }
  return { profile: 'release', platform: process.platform, arch: process.arch, A, B, warmup: 20, metrics, runs };
}

if (process.argv[1] && resolve(process.argv[1]) === import.meta.filename) {
  console.log(JSON.stringify(main(process.argv.slice(2))));
}
