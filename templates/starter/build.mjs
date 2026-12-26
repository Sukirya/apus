import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const { sdk } = JSON.parse(readFileSync(new URL("package.json", import.meta.url), "utf8"));
const compiler = resolve(fileURLToPath(new URL(".", import.meta.url)), sdk, "packages/apus-compiler/src");
const { bundleTsx } = await import(pathToFileURL(resolve(compiler, "compiler.mjs")));
const [entry, output] = process.argv.slice(2);
const { code, diagnostics, modules } = bundleTsx(resolve(entry), { autoMount: true });
for (const d of diagnostics) console.error(d.file ?? entry, d.line, d.column, d.code, d.message);
if (diagnostics.length) process.exit(1);
writeFileSync(output, code.replace(/^\/\/# sourceMappingURL=.*$/m, ""));
for (const path of ["frontend/build.mjs", "frontend/package.json", compiler, ...modules]) {
  console.log("cargo:rerun-if-changed=" + path);
}
