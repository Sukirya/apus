import assert from 'node:assert/strict';
import test from 'node:test';
import { parseRun } from './layout-ab.mjs';

const output = ['reference 481 123', 'reference 481 456', ...Array(101).fill('[100,200,300,400,1000]')].join('\r\n');

test('preserves nanoseconds and reports frame medians in milliseconds', () => {
  const run = parseRun(output);
  assert.equal(run.framesNs.length, 101);
  assert.equal(run.timings.frameMs.median, 0.001);
  assert.equal(run.timings.layoutMs.median, 0.0002);
});

test('rejects missing work, unchanged references and inconsistent stage sums', () => {
  for (const bad of [output.slice(0, output.lastIndexOf('\r')), output.replace('456', '123'),
    output.replace('481', '1'), output.replace('1000', '900'), output.replace('100,200', '0,300')]) {
    assert.throws(() => parseRun(bad));
  }
});
