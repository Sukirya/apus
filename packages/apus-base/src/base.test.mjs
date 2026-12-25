import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { bundleTsx, compileTsx } from "../../apus-compiler/src/compiler.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const baseRoot = resolve(here, "..");
const sourceDir = join(baseRoot, "src");
const repoRoot = resolve(baseRoot, "..", "..");

const sourceFiles = readdirSync(sourceDir).filter((name) => /\.(tsx?|js)$/.test(name));
assert.ok(sourceFiles.length >= 8, "expected headless component sources");

for (const name of sourceFiles) {
  const file = join(sourceDir, name);
  const source = readFileSync(file, "utf8");
  for (const match of source.matchAll(/from\s+"([^"]+)"/g)) {
    const specifier = match[1];
    assert.ok(
      specifier === "@apus/runtime" || specifier.startsWith("."),
      `${name} imports non-runtime module ${specifier}`
    );
  }
  if (name.endsWith(".tsx")) {
    assert.doesNotMatch(source, /\bclass=/, `${name} must stay unstyled`);
    const result = compileTsx(source, { filename: file, autoMount: false, check: true });
    assert.equal(result.diagnostics.length, 0, `${name}: ${JSON.stringify(result.diagnostics)}`);
  }
}

{
  const entry = join(repoRoot, "examples", "base-parity.tsx");
  const result = bundleTsx(entry);
  assert.equal(result.diagnostics.length, 0, JSON.stringify(result.diagnostics));
  assert.ok(result.modules.some((file) => file.endsWith(join("apus-base", "src", "index.tsx"))));
  assert.ok(result.modules.some((file) => file.endsWith(join("apus-base", "src", "button.tsx"))));
  assert.ok(result.modules.some((file) => file.endsWith(join("apus-base", "src", "select.tsx"))));
  for (const symbol of [
    "Button",
    "Checkbox",
    "Switch",
    "TabsTrigger",
    "DialogContent",
    "PopoverContent",
    "DropdownMenuItem",
    "SelectItem",
    "Tooltip",
  ]) {
    assert.ok(result.code.includes(`exports.${symbol}`), `bundle missing ${symbol}`);
  }
  const map = JSON.parse(result.map);
  assert.ok(map.sources.includes("./base-parity.tsx"));
  assert.ok(map.mappings.length > 0);
}

console.log("[ok] @apus/base headless contract & bundle tests passed");
