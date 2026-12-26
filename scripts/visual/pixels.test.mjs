import assert from "node:assert/strict";
import test from "node:test";
import { compare, decode, encode } from "./pixels.mjs";

const expected = { width: 3, height: 2, pixels: Buffer.from(Array.from({ length: 24 }, (_, i) => i)) };

test("RGBA scanlines round-trip and equal pixels pass", () => {
  const actual = decode(encode(expected));
  assert.deepEqual(actual, expected);
  assert.equal(compare(expected, actual), null);
});

test("counts changed pixels once, including alpha, and marks exact bounds", () => {
  const actual = decode(encode(expected));
  actual.pixels[7]++;
  actual.pixels[20] += 10;
  actual.pixels[21]++;
  const { message, diff } = compare(expected, actual);
  assert.equal(message, "2/6 pixels, max delta 10, bounds (1,0)-(2,1)");
  assert.equal(diff.pixels.toString("hex"), "00000000ff0066ff000000000000000000000000ff0066ff");
});

test("dimensions matter even for identical bytes", () => {
  assert.equal(compare(expected, { ...expected, width: 2, height: 3 }).message, "expected 3x2, got 2x3");
});

test("corruption and truncation fail closed", () => {
  const png = encode(expected);
  assert.throws(() => decode(png.subarray(0, -12)), /Missing PNG end/);
  png[42] ^= 1;
  assert.throws(() => decode(png), /CRC mismatch/);
});
