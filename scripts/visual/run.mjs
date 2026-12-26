import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { bundleTsx } from "../../packages/apus-compiler/src/compiler.mjs";
import { compare, decode, encode } from "./pixels.mjs";

const dir = import.meta.dirname;
const target = process.env.CARGO_TARGET_DIR || resolve(dir, "../../target");
const cli = resolve(process.env.APUS_BIN || join(target, "debug", process.platform === "win32" ? "apus.exe" : "apus"));
const args = process.argv.slice(2);
const update = args.length === 1 && args[0] === "--update";
if (args.length && !update) throw Error("Usage: node scripts/visual/run.mjs [--update]");
if (!existsSync(cli)) throw Error(`Missing ${cli}. Run cargo build -p apus-cli or set APUS_BIN.`);

const cases = [
  ["compact", 240, 172, 1, []],
  ["clicked", 240, 172, 1, ["--click", "32,32"]],
  ["wide", 352, 200, 1.5, []],
  ["scrolled", 352, 200, 1.5, ["--wheel", "90,100,44"]],
];

function render(work) {
  const { code, diagnostics } = bundleTsx(join(dir, "palette.tsx"));
  if (diagnostics.length) throw Error(diagnostics.map(d => `${d.line}:${d.column} ${d.message}`).join("\n"));
  const script = join(work, "palette.js");
  writeFileSync(script, code);
  const images = new Map();
  for (const [name, width, height, scale, actions] of cases) {
    const out = join(work, name + ".png");
    execFileSync(cli, ["render-js", script, "--backend", "software", "--width", String(width),
      "--height", String(height), "--scale", String(scale), ...actions, "--out", out]);
    const image = decode(readFileSync(out));
    if (image.width !== width * scale || image.height !== height * scale) {
      throw Error(`${name} expected ${width * scale}x${height * scale}, got ${image.width}x${image.height}`);
    }
    images.set(name, image);
  }
  return images;
}

function run(work) {
  const images = render(work);
  const baselines = join(dir, "baselines");
  if (update) {
    for (const [before, after] of [["compact", "clicked"], ["wide", "scrolled"]]) {
      if (images.get(before).pixels.equals(images.get(after).pixels)) throw Error(after + " had no effect");
    }
    mkdirSync(baselines, { recursive: true });
  }
  let artifacts;
  for (const [name, image] of images) {
    const file = join(baselines, name + ".png");
    if (update) {
      writeFileSync(file, encode(image));
      console.log("UPDATED", name);
      continue;
    }
    let mismatch;
    try {
      mismatch = compare(decode(readFileSync(file)), image);
    } catch (error) {
      mismatch = { message: `Cannot read ${file} (${error.message})` };
    }
    if (!mismatch) {
      console.log("PASS", name);
      continue;
    }
    artifacts ??= mkdtempSync(join(dir, "artifacts", "failure-"));
    writeFileSync(join(artifacts, name + ".actual.png"), encode(image));
    if (mismatch.diff) writeFileSync(join(artifacts, name + ".diff.png"), encode(mismatch.diff));
    console.error("FAIL", name, mismatch.message);
    process.exitCode = 1;
  }
  if (artifacts) console.error("Visual artifacts in", artifacts);
}

mkdirSync(join(dir, "artifacts"), { recursive: true });
const work = mkdtempSync(join(dir, "artifacts", "render-"));
try {
  run(work);
} finally {
  rmSync(work, { recursive: true, force: true });
}
