import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { createHash } from 'node:crypto';

const source = process.argv[2];
if (!source) throw Error('Usage: node scripts/generate-graphemes.mjs <Unicode 17.0 data directory>');
const hashes = {
  DerivedCoreProperties: '24C7FED1195C482FAAEFD5C1E7EB821C5EE1FB6DE07ECDBAA64B56A99DA22C08',
  'emoji-data': '2CB2BB9455CDA83E8481541ECF5B6DFDA66A3BB89EFA3FA7C5297ECCF607B72B',
  GraphemeBreakProperty: 'D6B51D1D2AE5C33B451B7ED994B48F1F4DC62B2272A5831E7FD418514A6BAE89',
  GraphemeBreakTest: 'E2D134D2C52919BACE503EBB6A551C1855FE1A1FAEC18478C78FFF254A1793EC',
};
const output = new URL('../crates/apus-text/unicode/', import.meta.url);
function rows(name) {
  const text = readFileSync(join(source, name + '.txt'), 'utf8');
  const digest = createHash('sha256').update(text).digest('hex').toUpperCase();
  if (digest !== hashes[name]) throw Error('Expected unmodified Unicode 17.0 data for ' + name);
  return text.split('\n').map(line => line.split('#')[0].trim()).filter(Boolean);
}

const properties = Buffer.alloc(0x110000);
const classes = ['Other', 'CR', 'LF', 'Control', 'L', 'V', 'T', 'LV', 'LVT', 'Extend',
  'ZWJ', 'SpacingMark', 'Prepend', 'Regional_Indicator'];
for (const name of ['GraphemeBreakProperty', 'DerivedCoreProperties', 'emoji-data']) {
  for (const row of rows(name)) {
    const [range, key, value] = row.split(/\s*;\s*/);
    let bits;
    if (name === 'GraphemeBreakProperty') bits = classes.indexOf(key);
    else if (key === 'InCB') bits = { Consonant: 16, Extend: 32, Linker: 64 }[value];
    else if (key === 'Extended_Pictographic') bits = 128;
    else continue;
    if (!(bits > 0)) throw Error(row);
    const [lo, hi = lo] = range.split('..').map(hex => parseInt(hex, 16));
    for (let i = lo; i <= hi; i++) properties[i] |= bits;
  }
}

const index = Buffer.alloc(properties.length / 256);
const pages = new Map();
for (let i = 0; i < index.length; i++) {
  const page = properties.subarray(i * 256, (i + 1) * 256).toString('hex');
  if (!pages.has(page)) pages.set(page, pages.size);
  if (pages.size > 256) throw Error('Page index overflow');
  index[i] = pages.get(page);
}
const tests = rows('GraphemeBreakTest').join('\n') + '\n';
const blocks = Array.from(pages.keys(), key => Buffer.from(key, 'hex'));
writeFileSync(new URL('grapheme.bin', output), Buffer.concat([index, ...blocks]));
writeFileSync(new URL('breaks.txt', output), tests);
