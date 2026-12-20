#!/usr/bin/env node
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, relative, resolve } from "node:path";
import { compileTsx } from "./compiler.mjs";

const [, , input, output] = process.argv;
if (!input) {
  console.error("usage: node cli.mjs <input.tsx> [output.js]");
  process.exit(2);
}

const source = readFileSync(input, "utf8");
const t0 = performance.now();
const { code, map, diagnostics } = compileTsx(source, { filename: input, autoMount: true });
const ms = performance.now() - t0;

if (diagnostics.length > 0) {
  for (const d of diagnostics) {
    const label = typeof d.code === "number" ? `TS${d.code}` : d.code;
    console.error(`${input}:${d.line}:${d.column} ${label}: ${d.message}`);
  }
  process.exit(1);
}

if (output) {
  const outPath = resolve(output);
  const mapPath = `${outPath}.map`;
  const mapName = basename(mapPath);
  const mapData = map ? JSON.parse(map) : null;
  if (mapData) {
    mapData.file = basename(outPath);
    mapData.sources = [relative(dirname(outPath), resolve(input)).replaceAll("\\", "/")];
  }
  const outCode = map
    ? code.replace(/^\/\/# sourceMappingURL=.*$/m, `//# sourceMappingURL=${mapName}`)
    : code;
  mkdirSync(dirname(outPath), { recursive: true });
  writeFileSync(outPath, outCode, "utf8");
  if (mapData) writeFileSync(mapPath, JSON.stringify(mapData), "utf8");
  console.log(
    `compiled ${input} -> ${output}${mapData ? ` + ${mapName}` : ""} (${outCode.length} bytes, ${ms.toFixed(2)} ms)`
  );
} else {
  process.stdout.write(code.replace(/^\/\/# sourceMappingURL=.*\r?\n?/m, ""));
}
