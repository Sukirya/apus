import assert from 'node:assert/strict';
import test from 'node:test';
import { parseBench, summarizeSamples, summary } from './native.mjs';

const output = [
  'backend:       software (CPU tiles)',
  'scene:         1920x1080, 292 nodes (checksum 8294451)',
  ...['layout', 'display_list', 'raster', 'frame total'].map((key, i) =>
    key + ':  median ' + (i + 1) + '.000 ms  (range 0.001 .. 5.000 ms, n=61)'),
  'memory (KiB):  baseline=7068 -> after_frames=44508 (peak=53492)',
].join('\r\n');

test('aggregates numeric values without dropping outliers', () => {
  assert.deepEqual(summary([22, 1, 3, 7, 5]), { median: 5, min: 1, max: 22, n: 5 });
  assert.throws(() => summary([1, 2, 3, 4]));
  assert.throws(() => summary([1, 2, 3, 4, NaN]));
});

test('extracts process working sets and stage medians', () => {
  assert.deepEqual(parseBench(output, true), { checksum: '8294451', layoutMs: 1, displayListMs: 2, rasterMs: 3,
    frameMs: 4, workingSetKiB: 44508, peakKiB: 53492 });
  const missing = output.split('memory')[0];
  assert.throws(() => parseBench(missing, true));
  assert.equal(parseBench(missing, false).workingSetKiB, undefined);
});

test('rejects duplicate bench fields even when the values agree', () => {
  for (const line of output.split('\r\n')) {
    assert.throws(() => parseBench(output + '\n' + line, false), /duplicate bench field/, line);
  }
  assert.throws(() => parseBench(output.replace('after_frames=', 'after_frames=42 -> after_frames='), true));
});

test('compares final frame checksums exactly across five runs and summarizes only numbers', () => {
  const parse = value => parseBench(output.replace('8294451', value), true);
  const checksum = '18446744073709551615';
  const runs = Array.from({ length: 5 }, () => parse(checksum));
  const report = summarizeSamples(runs);
  assert.equal(report.checksum, checksum);
  assert.equal(report.results.frameMs.n, 5);
  assert.ok(!('checksum' in report.results));
  assert.ok(report.samples.every(sample => !('checksum' in sample)));
  for (const i of [1, 2, 3, 4]) {
    assert.throws(() => summarizeSamples(runs.with(i, parse('18446744073709551614'))), /checksum changed/);
  }
  assert.throws(() => parse('18446744073709551616'), /checksum exceeds u64/);
});

test('rejects degraded or inconsistent output', () => {
  for (const [from, to] of [['292', '1'], ['8294451', '0'], ['software', 'gpu'], ['1920', '760'],
    ['n=61', 'n=1'], ['raster', 'render'], ['4.000', '2.000'], ['5.000', '0.001'], ['53492', '42']]) {
    assert.throws(() => parseBench(output.replace(from, to), true), from);
  }
});
