#!/usr/bin/env node
import { mkdirSync, writeFileSync } from "node:fs";
import { basename, dirname, relative, resolve } from "node:path";
import { utilityInventory } from "./tailwind.mjs";
import { bundleTsx } from "./compiler.mjs";

const args = process.argv.slice(2);
const sourceLocations = args.includes("--source-locations");
const positional = args.filter(arg => arg !== "--source-locations");
const [input, output] = positional;
if (input === "--utilities") {
  console.log(JSON.stringify(utilityInventory, null, 2));
  process.exit(0);
}
if (!input || positional.length > 2 || positional.some(arg => arg.startsWith("--"))) {
  console.error("usage: node cli.mjs <input.tsx> [output.js] [--source-locations]");
  process.exit(2);
}

const t0 = performance.now();
const { code, map, diagnostics } = bundleTsx(input, { autoMount: true, sourceLocations });
const ms = performance.now() - t0;

if (diagnostics.length > 0) {
  for (const d of diagnostics) {
    const label = typeof d.code === "number" ? `TS${d.code}` : d.code;
    console.error(`${d.file ?? input}:${d.line}:${d.column} ${label}: ${d.message}`);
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
    mapData.sources = mapData.sources.map((source) =>
      relative(dirname(outPath), resolve(dirname(resolve(input)), source)).replaceAll("\\", "/")
    );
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
