import { crc32, deflateSync, inflateSync } from "node:zlib";

const signature = Buffer.from("89504e470d0a1a0a", "hex");
const format = Buffer.from([8, 6, 0, 0, 0]);

function chunk(type, data = Buffer.alloc(0)) {
  const bytes = Buffer.alloc(data.length + 12);
  bytes.writeUInt32BE(data.length);
  bytes.write(type, 4);
  data.copy(bytes, 8);
  bytes.writeUInt32BE(crc32(bytes.subarray(4, -4)), bytes.length - 4);
  return bytes;
}

export function encode({ width, height, pixels }) {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width);
  header.writeUInt32BE(height, 4);
  format.copy(header, 8);
  const stride = width * 4;
  const rows = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    pixels.copy(rows, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
  }
  return Buffer.concat([signature, chunk("IHDR", header), chunk("IDAT", deflateSync(rows)), chunk("IEND")]);
}

/** Accepts only non-interlaced RGBA8 PNGs with unfiltered scanlines. */
export function decode(bytes) {
  if (!bytes.subarray(0, 8).equals(signature)) throw Error("Invalid PNG signature");
  const parts = [];
  let width, height;
  for (let pos = 8; pos < bytes.length;) {
    const end = pos + 8 + bytes.readUInt32BE(pos);
    const type = bytes.toString("ascii", pos + 4, pos + 8);
    const data = bytes.subarray(pos + 8, end);
    if (crc32(bytes.subarray(pos + 4, end)) !== bytes.readUInt32BE(end)) throw Error(type + " CRC mismatch");
    if (type === "IHDR" && pos === 8 && data.subarray(8).equals(format)) {
      width = data.readUInt32BE();
      height = data.readUInt32BE(4);
    } else if (!width || !height) throw Error("Expected RGBA8 PNG");
    if (type === "IDAT") parts.push(data);
    pos = end + 4;
    if (type !== "IEND") continue;
    if (data.length || pos !== bytes.length) throw Error("Invalid PNG ending");
    const stride = width * 4;
    const rows = inflateSync(Buffer.concat(parts), { maxOutputLength: (stride + 1) * height });
    if (rows.length !== (stride + 1) * height) throw Error("Invalid PNG size");
    const pixels = Buffer.alloc(stride * height);
    for (let y = 0; y < height; y++) {
      const offset = y * (stride + 1);
      if (rows[offset] !== 0) throw Error("Unsupported PNG filter");
      rows.copy(pixels, y * stride, offset + 1, offset + 1 + stride);
    }
    return { width, height, pixels };
  }
  throw Error("Missing PNG end");
}

export function compare(expected, { width, height, pixels }) {
  if (width !== expected.width || height !== expected.height) {
    return { message: `expected ${expected.width}x${expected.height}, got ${width}x${height}` };
  }
  if (pixels.equals(expected.pixels)) return null;
  const mask = Buffer.alloc(pixels.length);
  let count = 0, maxDelta = 0, left = width, top = height, right = 0, bottom = 0;
  for (let i = 0; i < pixels.length; i += 4) {
    let delta = 0;
    for (let j = i; j < i + 4; j++) delta = Math.max(delta, Math.abs(pixels[j] - expected.pixels[j]));
    if (!delta) continue;
    mask.writeUInt32BE(0xff0066ff, i);
    count++;
    maxDelta = Math.max(maxDelta, delta);
    const x = (i / 4) % width, y = Math.floor(i / 4 / width);
    left = Math.min(left, x);
    right = Math.max(right, x);
    top = Math.min(top, y);
    bottom = Math.max(bottom, y);
  }
  return {
    message: `${count}/${width * height} pixels, max delta ${maxDelta}, bounds (${left},${top})-(${right},${bottom})`,
    diff: { width, height, pixels: mask },
  };
}
