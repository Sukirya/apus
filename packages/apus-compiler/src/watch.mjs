#!/usr/bin/env node
import { mkdirSync, readFileSync, watch, writeFileSync } from "node:fs";
import { basename, dirname, relative, resolve } from "node:path";
import { bundleTsx } from "./compiler.mjs";

const [, , inputArg, outputArg] = process.argv;
if (!inputArg || !outputArg) {
  console.error("usage: node watch.mjs <input.tsx> <output.js>");
  process.exit(2);
}

const inputPath = resolve(inputArg);
const outPath = resolve(outputArg);
const mapPath = `${outPath}.map`;
const mapName = basename(mapPath);
const targetBase = basename(inputPath).toLowerCase();

let version = 0;
let lastSource = null;
let debounceTimer = null;
const watchedFiles = new Set([targetBase]);
const dirWatchers = new Map();

function emit(obj) {
  process.stdout.write(`${JSON.stringify(obj)}\n`);
}

function normalizeFile(filePath) {
  return filePath.toLowerCase();
}

function syncWatchers(modulePaths) {
  watchedFiles.clear();
  watchedFiles.add(targetBase);
  const dirs = new Set([dirname(inputPath)]);
  for (const modulePath of modulePaths) {
    watchedFiles.add(normalizeFile(basename(modulePath)));
    dirs.add(dirname(modulePath));
  }
  for (const [dir, watcher] of dirWatchers) {
    if (!dirs.has(dir)) {
      watcher.close();
      dirWatchers.delete(dir);
    }
  }
  for (const dir of dirs) {
    if (dirWatchers.has(dir)) continue;
    try {
      const watcher = watch(dir, { persistent: true }, (_eventType, filename) => {
        if (!filename) return;
        const name = normalizeFile(filename.toString());
        if (!watchedFiles.has(name)) return;
        if (debounceTimer !== null) clearTimeout(debounceTimer);
        debounceTimer = setTimeout(() => {
          debounceTimer = null;
          rebuild(false);
        }, 40);
      });
      dirWatchers.set(dir, watcher);
    } catch {
      dirWatchers.delete(dir);
    }
  }
}

function rebuild(force = false) {
  let source;
  try {
    source = readFileSync(inputPath, "utf8");
  } catch (err) {
    emit({
      type: "error",
      ms: 0,
      lines: [`${inputArg}: failed to read source (${err.message})`],
    });
    return;
  }
  if (!force && source === lastSource) return;

  const t0 = performance.now();
  const result = bundleTsx(inputPath, {
    autoMount: true,
    hmr: true,
    reuseProgram: true,
  });
  const ms = Math.round((performance.now() - t0) * 10) / 10;

  if (result.modules) syncWatchers(result.modules);

  if (result.diagnostics.length > 0) {
    const lines = result.diagnostics.map((d) => {
      const label = typeof d.code === "number" ? `TS${d.code}` : d.code;
      return `${d.file ?? basename(inputPath)}:${d.line}:${d.column} ${label}: ${d.message}`;
    });
    emit({ type: "error", ms, lines });
    return;
  }

  lastSource = source;
  const { code, map } = result;
  const mapData = map ? JSON.parse(map) : null;
  if (mapData) {
    mapData.file = basename(outPath);
    mapData.sources = mapData.sources.map((src) =>
      relative(dirname(outPath), resolve(dirname(inputPath), src)).replaceAll("\\", "/")
    );
  }
  const outCode = code;
  mkdirSync(dirname(outPath), { recursive: true });
  writeFileSync(outPath, outCode, "utf8");
  if (mapData) writeFileSync(mapPath, JSON.stringify(mapData), "utf8");

  version += 1;
  emit({ type: "ok", path: outPath, ms, version });
}

rebuild(true);

function closeWatchers() {
  for (const watcher of dirWatchers.values()) watcher.close();
  dirWatchers.clear();
}

process.stdin.resume();
process.stdin.on("end", () => {
  closeWatchers();
  process.exit(0);
});
process.on("SIGINT", () => {
  closeWatchers();
  process.exit(0);
});
process.on("SIGTERM", () => {
  closeWatchers();
  process.exit(0);
});
