import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync, unlinkSync, writeFileSync } from 'node:fs';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

function run(status, ...args) {
  const entry = fileURLToPath(new URL('./run.mjs', import.meta.url));
  const result = spawnSync(process.execPath, [entry, ...args], { encoding: 'utf8' });
  assert.equal(result.status, status, result.stderr || result.stdout);
  return JSON.parse(result.stdout);
}

test('default run checks bounded scrolling and streaming without a timing gate', () => {
  const report = run(0);
  assert.equal(report.ok, true);
  assert.equal(report.comparison, undefined);
  const { virtualList, markdown } = report.results;
  assert.equal(virtualList.items, 10000);
  assert.equal(virtualList.peakRows, 20);
  assert.equal(virtualList.lastItem, 9999);
  assert.equal(markdown.blocks, 500);
  assert.ok(markdown.chunks > 1000);
  for (const result of Object.values(report.results)) assert.ok(result.medianMs > 0);
});

test('explicit baseline accepts a fast run, flags a slowdown and rejects incomplete data', t => {
  const path = fileURLToPath(new URL('./test-' + process.pid + '.json', import.meta.url));
  const baseline = run(0, '--out', path);
  t.after(() => unlinkSync(path));
  assert.deepEqual(JSON.parse(readFileSync(path, 'utf8')), baseline);
  assert.match(run(1, '--out', path, '--max-regression-pct', 'bad').outputError, /EEXIST/);
  assert.deepEqual(JSON.parse(readFileSync(path, 'utf8')), baseline);
  for (const result of Object.values(baseline.results)) result.medianMs = 100000;
  writeFileSync(path, JSON.stringify(baseline));
  assert.equal(run(0, '--baseline', path).comparison.virtualList.regressed, false);
  baseline.results.markdown.medianMs = 0.00001;
  writeFileSync(path, JSON.stringify(baseline));
  const report = run(1, '--baseline', path, '--max-regression-pct', '0');
  assert.equal(report.ok, false);
  assert.equal(report.comparison.markdown.regressed, true);
  assert.equal(report.maxRegressionPct, 0);
  delete baseline.results.markdown;
  writeFileSync(path, JSON.stringify(baseline));
  assert.match(run(1, '--baseline', path).error, /markdown/);
  writeFileSync(path, JSON.stringify({ ...baseline, platform: 'other' }));
  assert.match(run(1, '--baseline', path).error, /incompatible baseline platform/);
});

test('thresholds require a baseline and a finite nonnegative percentage', () => {
  assert.match(run(1, '--max-regression-pct', '10').error, /requires --baseline/);
  assert.match(run(1, '--max-regression-pct=NaN').error, /invalid/);
});
