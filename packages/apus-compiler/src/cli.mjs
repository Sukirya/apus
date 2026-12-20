#!/usr/bin/env node
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { compileTsx } from "./compiler.mjs";

const [, , input, output] = process.argv;
if (!input) {
  console.error("usage: node cli.mjs <input.tsx> [output.js]");
  process.exit(2);
}

const source = readFileSync(input, "utf8");
const t0 = performance.now();
const { code, diagnostics } = compileTsx(source, { filename: input, autoMount: true });
const ms = performance.now() - t0;

if (diagnostics.length > 0) {
  for (const d of diagnostics) {
    console.error(`${input}:${d.line}:${d.column} TS${d.code}: ${d.message}`);
  }
  process.exit(1);
}

if (output) {
  mkdirSync(dirname(resolve(output)), { recursive: true });
  writeFileSync(output, code, "utf8");
  console.log(`compiled ${input} -> ${output} (${code.length} bytes, ${ms.toFixed(2)} ms)`);
} else {
  process.stdout.write(code);
}
