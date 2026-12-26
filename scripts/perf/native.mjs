import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { decode } from '../visual/pixels.mjs';

const cwd = resolve(import.meta.dirname, '../..');
const run = (file, args) => execFileSync(file, args, { cwd, encoding: 'utf8', windowsHide: true });

export function summary(values) {
  assert.ok(values.length >= 5 && values.every(x => Number.isFinite(x) && x >= 0));
  const sorted = values.toSorted((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return { median: (sorted[mid] + sorted[sorted.length - 1 - mid]) / 2,
    min: sorted[0], max: sorted.at(-1), n: sorted.length };
}

export function parseBench(output, requireMemory) {
  const keys = { layout: 'layoutMs', display_list: 'displayListMs', raster: 'rasterMs', 'frame total': 'frameMs' };
  const fields = new Map();
  for (const line of output.split(/\r?\n/)) {
    const field = /^([^:]+): *(.*)$/.exec(line);
    if (!field) continue;
    const [, name, value] = field;
    if (!Object.hasOwn(keys, name) && !['backend', 'scene', 'render', 'memory (KiB)'].includes(name)) continue;
    assert.ok(!fields.has(name), 'duplicate bench field: ' + name);
    fields.set(name, value);
  }
  assert.equal(fields.get('backend'), 'software (CPU tiles)');
  const scene = /^1920x1080, 292 nodes \(checksum ([1-9]\d{0,19})\)$/.exec(fields.get('scene'));
  assert.ok(scene, 'invalid scene or checksum');
  const checksum = scene[1];
  assert.ok(checksum.length < 20 || checksum <= '18446744073709551615', 'checksum exceeds u64');
  const metrics = {};
  for (const [name, key] of Object.entries(keys)) {
    const timing = /^median ([\d.]+) ms +\(range ([\d.]+) \.\. ([\d.]+) ms, n=(\d+)\)$/.exec(fields.get(name));
    assert.ok(timing, 'missing or invalid timing: ' + name);
    const [, median, min, max, count] = timing;
    assert.ok(+count === 61 && +min <= +median && +median <= +max && Number.isFinite(+max), 'invalid frame range');
    metrics[key] = +median;
  }
  const { layoutMs, displayListMs, rasterMs, frameMs } = metrics;
  assert.ok(rasterMs > 0 && frameMs >= Math.max(layoutMs, displayListMs, rasterMs), 'missing or inconsistent timings');
  if (fields.has('memory (KiB)')) {
    const parts = fields.get('memory (KiB)').split('after_frames=');
    assert.equal(parts.length, 2, 'expected one after_frames value');
    const memory = /^(\d+) \(peak=(\d+)\)$/.exec(parts[1]);
    assert.ok(memory, 'invalid memory');
    metrics.workingSetKiB = +memory[1];
    metrics.peakKiB = +memory[2];
    assert.ok(metrics.workingSetKiB > 0 && metrics.peakKiB >= metrics.workingSetKiB && Number.isSafeInteger(metrics.peakKiB), 'invalid memory');
  } else assert.ok(!requireMemory, 'missing Windows working set');
  return { checksum, ...metrics };
}

export function summarizeSamples(runs) {
  const checksum = runs[0].checksum;
  const samples = runs.map(({ checksum: actual, ...metrics }, i) => {
    assert.equal(actual, checksum, 'final frame checksum changed in sample ' + (i + 1));
    return metrics;
  });
  const results = Object.fromEntries(Object.keys(samples[0]).map(key => [key, summary(samples.map(s => s[key]))]));
  return { checksum, samples, results };
}

function sample(dir, binary) {
  const js = join(dir, 'showcase.js');
  const png = join(dir, 'showcase.png');
  const start = performance.now();
  const log = run(process.execPath, ['packages/apus-compiler/src/cli.mjs', 'examples/showcase.tsx', js]);
  const compileWallMs = performance.now() - start;
  const bundleMs = Number(/ bytes, ([\d.]+) ms\)/.exec(log)?.[1]);
  const code = readFileSync(js);
  assert.ok(bundleMs > 0 && bundleMs <= compileWallMs && code.length > 0, 'invalid compilation');
  const args = [js, '--backend', 'software', '--width', '1920', '--height', '1080'];
  const metrics = parseBench(run(binary, ['bench', ...args, '--frames', '61']), process.platform === 'win32');
  const stats = run(binary, ['render-js', ...args, '--stats', '--out', png]);
  assert.match(stats, /nodes: 292, draw commands: [1-9]\d*, actions: 0/);
  const { width, height, pixels } = decode(readFileSync(png));
  assert.ok(width === 1920 && height === 1080 && pixels.some((x, i) => i % 4 !== 3 && x !== pixels[i % 4]), 'blank or wrong size');
  return { code, metrics: { compileWallMs, bundleMs, ...metrics } };
}

function main() {
  const { values } = parseArgs({ options: { release: { type: 'string' }, rust: { type: 'boolean' } } });
  assert.ok(!(values.release && values.rust), '--rust builds its own release');
  const samples = [];
  let expected;
  for (let i = 0; i < 5; i++) {
    const dir = mkdtempSync(join(import.meta.dirname, '.native-'));
    try {
      const target = values.rust ? dir : resolve(values.release ?? join(cwd, 'target'));
      const binary = join(target, 'release', process.platform === 'win32' ? 'apus.exe' : 'apus');
      const start = performance.now();
      if (values.rust) run('cargo', ['build', '--locked', '--release', '-p', 'apus-cli', '--target-dir', dir]);
      const rustBuildMs = performance.now() - start;
      const { code, metrics } = sample(dir, binary);
      expected ??= code;
      assert.ok(expected.equals(code), 'bundle changed during measurement');
      if (values.rust) metrics.rustBuildMs = rustBuildMs;
      samples.push(metrics);
    } finally {
      rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
    }
  }
  const report = summarizeSamples(samples);
  return { node: process.version, platform: process.platform, arch: process.arch, profile: 'release',
    scene: 'showcase 1920x1080 software', framesPerRun: 61, bundleBytes: expected.length,
    memoryAvailable: !!report.results.workingSetKiB, ...report, verdict: 'inconclusive' };
}

if (process.argv[1] && resolve(process.argv[1]) === import.meta.filename) {
  console.log(JSON.stringify(main(), null, 2));
}
