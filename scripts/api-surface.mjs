#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const APUS_ROOT = resolve(SCRIPT_DIR, "..");
const API_PATH = join(APUS_ROOT, "API.md");
const STYLE_JSON_PATH = join(APUS_ROOT, "packages", "apus-compiler", "src", "style-properties.json");

const GLOBAL_NOTES = {
  console: "`log`, `warn`, `error` (host stdout/stderr)",
  performance: "`now()` in milliseconds since start",
  setTimeout: "timers bridged to host event loop",
  setInterval: "repeating timer bridged to host event loop",
  clearTimeout: "cancels `setTimeout`",
  clearInterval: "cancels `setInterval`",
  queueMicrotask: "microtask queue via resolved promise",
  AbortController: "controller with `signal` and `abort(reason?)`",
  AbortSignal: "abort signal accepted by `fetch` and `streamSSE`",
  fetch: "HTTP bridge; returns `Promise<FetchResponse>`",
  WebSocket: "WebSocket bridge with `onopen`/`onmessage`/`onclose`/`onerror`",
};

const LIMITATIONS = [
  "Styling is inline only: `style` takes a declaration string or object map. There are no CSS classes, stylesheets, media queries, CSS variables, or theme tokens.",
  "Layout covers flexbox plus a basic grid (`grid-template-columns`/`grid-template-rows`, `span <n>` placement). There is no `transform`, `animation`/`@keyframes`, `display: block`, floats, or container queries.",
  "Colors are hex only (`#rgb`, `#rrggbb`, `#rrggbbaa`); `background` accepts one color or a two-stop `linear-gradient`, and only `px`/`%`/`auto`/`fr` units exist.",
  "JSX exposes only `view`, `text`, `input`, `image`/`img`, `Show`, and `For`. There is no DOM (`document`, `window`, `localStorage`), portal, or routing layer.",
  "Text selection is per node: a drag selection cannot span separate text nodes or containers. Keyboard handlers receive the key name and click handlers receive no event object.",
  "The tree is single-root (`mount` once); handlers do not expose `preventDefault`/`stopPropagation`, and there is no accessibility tree or focus trap.",
];

function readText(relativePath) {
  return readFileSync(join(APUS_ROOT, relativePath), "utf8");
}

function loadStyleManifest() {
  let raw;
  try {
    raw = execFileSync("cargo", ["run", "-q", "-p", "apus-cli", "--", "style-manifest"], {
      cwd: APUS_ROOT,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    });
  } catch (error) {
    const stderr = error && error.stderr ? String(error.stderr).trim() : "";
    throw new Error(
      `failed to run \`cargo run -q -p apus-cli -- style-manifest\`${stderr ? `:\n${stderr}` : ""}`
    );
  }
  let parsed;
  try {
    parsed = JSON.parse(raw.trim());
  } catch (error) {
    throw new Error(`style-manifest output is not valid JSON: ${error.message}`);
  }
  if (!Array.isArray(parsed) || parsed.length === 0) {
    throw new Error("style-manifest returned no properties");
  }
  return parsed;
}

function parseFields(body) {
  const fields = [];
  let pending = "";
  for (const rawLine of body.split(/\r?\n/)) {
    const line = (pending ? `${pending} ${rawLine.trim()}` : rawLine).trim();
    if (!line) continue;
    if (!line.endsWith(";")) {
      pending = line;
      continue;
    }
    pending = "";
    const match = line.match(/^(\w+)(\?)?:\s*(.+);$/);
    if (match) {
      fields.push({ name: match[1], optional: Boolean(match[2]), type: match[3].trim() });
    }
  }
  return fields;
}

function parseInterfaces(dtsSource) {
  const interfaces = new Map();
  const ifaceRe = /export interface (\w+)(?:<[^>]*>)?(?:\s+extends\s+[^{]+)?\s*\{([\s\S]*?)\n\}/g;
  for (const match of dtsSource.matchAll(ifaceRe)) {
    interfaces.set(match[1], parseFields(match[2]));
  }
  return interfaces;
}

function parseIntrinsics(compilerSource, interfaces) {
  const shimMatch = compilerSource.match(/const JSX_SHIM_SOURCE = `([\s\S]*?)`;/);
  if (!shimMatch) throw new Error("cannot locate JSX_SHIM_SOURCE in compiler.mjs");
  const intrinsicRe = /^\s*(\w+): import\("@apus\/runtime"\)\.(\w+)/gm;
  const intrinsics = [];
  for (const match of shimMatch[1].matchAll(intrinsicRe)) {
    const fields = interfaces.get(match[2]);
    if (!fields) throw new Error(`missing interface ${match[2]} in index.d.ts`);
    intrinsics.push({ tag: match[1], iface: match[2], props: fields });
  }
  if (intrinsics.length === 0) {
    throw new Error("no intrinsic elements found in compiler.mjs JSX shim");
  }
  const setMatch = compilerSource.match(/const INTRINSICS = new Set\(\[([^\]]*)\]\)/);
  if (setMatch) {
    const declared = [
      ...new Set([...setMatch[1].matchAll(/"(\w+)"/g)].map((match) => match[1])),
    ].sort();
    const shimmed = [...new Set(intrinsics.map((intrinsic) => intrinsic.tag))].sort();
    if (declared.join(",") !== shimmed.join(",")) {
      throw new Error(
        `compiler.mjs INTRINSICS (${declared.join(", ")}) and JSX shim (${shimmed.join(", ")}) diverge`
      );
    }
  }
  return intrinsics;
}

function extractExportBlocks(source) {
  const blocks = [];
  let current = null;
  for (const line of source.split(/\r?\n/)) {
    const head = line.match(/^export (function|class) (\w+)/);
    if (head) {
      if (current) blocks.push(current);
      current = { kind: head[1], name: head[2], lines: [line] };
    } else if (current && /^(?:export |globalThis\.|let |const |function |if |class )/.test(line)) {
      blocks.push(current);
      current = null;
    } else if (current) {
      current.lines.push(line);
    }
  }
  if (current) blocks.push(current);
  return blocks.map((block) => ({
    kind: block.kind,
    name: block.name,
    firstLine: block.lines[0],
    body: block.lines.join("\n"),
  }));
}

function parseRuntimeExports(blocks) {
  return blocks.map((block) => {
    if (block.kind === "class") {
      return { name: block.name, signature: `class ${block.name}` };
    }
    const match = block.firstLine.match(/^export function (\w+)\(([^)]*)\)/);
    return {
      name: block.name,
      signature: match ? `${block.name}(${match[2]})` : `${block.name}(...)`,
    };
  });
}

function parseHostBridges(blocks) {
  const bridges = [];
  for (const block of blocks) {
    const refs = [
      ...new Set(
        [...block.body.matchAll(/globalThis\.(__apus_[A-Za-z0-9_]*)/g)].map((match) => match[1])
      ),
    ];
    if (refs.length > 0) bridges.push({ name: block.name, refs });
  }
  return bridges;
}

function parseHostGlobals(runtimeSource, apusJsSource) {
  const sources = [
    [runtimeSource, /globalThis\.([A-Za-z]\w*)\s*=/g, "runtime.js installs on `globalThis` if absent"],
    [apusJsSource, /globals\.set\("([A-Za-z]\w*)"/g, "apus-js host global"],
  ];
  const seen = new Set();
  const globals = [];
  for (const [source, pattern, note] of sources) {
    for (const match of source.matchAll(pattern)) {
      if (seen.has(match[1])) continue;
      seen.add(match[1]);
      globals.push({ name: match[1], source: note });
    }
  }
  return globals;
}

function parseCliUsage(mainRsSource) {
  const usageMatch = mainRsSource.match(/const USAGE: &str = "\\\r?\n([\s\S]*?)";/);
  if (!usageMatch) throw new Error("cannot locate USAGE string in apus-cli main.rs");
  const commands = [];
  for (const rawLine of usageMatch[1].split(/\r?\n/)) {
    const match = rawLine.trim().match(/^apus\s+([a-z][a-z-]*)(?:\s+(.*))?$/);
    if (!match) continue;
    const subcommand = match[1];
    const rest = match[2] ?? "";
    const positionals = [];
    for (const token of rest.split(/\s+/).filter(Boolean)) {
      if (token.startsWith("[")) break;
      positionals.push(token);
    }
    const flags = [
      ...rest.matchAll(/--[a-z][a-z-]*(?:\s+(?:<[^>]+>|[a-z]+(?:\|[a-z]+)+))?/g),
    ].map((flag) => flag[0]);
    commands.push({ subcommand, positionals, flags });
  }
  if (commands.length === 0) throw new Error("no commands parsed from USAGE");
  return commands;
}

function markdownCell(value) {
  return String(value).replaceAll("|", "\\|").replaceAll("\n", " ");
}

function codeCell(value) {
  return markdownCell(value).replaceAll("`", "\\`");
}

function formatProps(props) {
  if (props.length === 0) return "—";
  return props
    .map((prop) => markdownCell(`\`${prop.name}${prop.optional ? "?" : ""}: ${prop.type}\``))
    .join(", ");
}

function buildMarkdown({ manifest, intrinsics, components, runtimeExports, hostGlobals, bridges, cli }) {
  const lines = [
    "# Apus API Surface",
    "",
    "Generated by `node scripts/api-surface.mjs`; do not edit by hand. Verify with `node scripts/api-surface.mjs --check`.",
    "",
    "## Intrinsic JSX elements",
    "",
    "| Element | Props | Events |",
    "|---|---|---|",
  ];
  for (const intrinsic of intrinsics) {
    const events = intrinsic.props.filter((prop) => /^on[A-Z]/.test(prop.name));
    const props = intrinsic.props.filter((prop) => !/^on[A-Z]/.test(prop.name));
    lines.push(`| \`${intrinsic.tag}\` | ${formatProps(props)} | ${formatProps(events)} |`);
  }
  lines.push(
    "",
    "Runtime components (PascalCase, run-once initialization):",
    "",
    "| Component | Props |",
    "|---|---|"
  );
  for (const component of components) {
    lines.push(`| \`<${component.name}>\` | ${formatProps(component.props)} |`);
  }
  lines.push(
    "",
    "## Runtime API (`@apus/runtime`)",
    "",
    "| Export | Signature |",
    "|---|---|"
  );
  for (const item of runtimeExports) {
    lines.push(`| \`${item.name}\` | \`${codeCell(item.signature)}\` |`);
  }
  lines.push(
    "",
    "## Host globals and bridges",
    "",
    "| Global | Source | Notes |",
    "|---|---|---|"
  );
  for (const item of hostGlobals) {
    lines.push(`| \`${item.name}\` | ${item.source} | ${markdownCell(GLOBAL_NOTES[item.name] ?? "—")} |`);
  }
  lines.push(
    "",
    "Host-backed runtime exports (internal `__apus_*` bridge globals are not app API):",
    "",
    "| Export | Host bridge |",
    "|---|---|"
  );
  for (const bridge of bridges) {
    lines.push(`| \`${bridge.name}\` | ${bridge.refs.map((ref) => `\`${ref}\``).join(", ")} |`);
  }
  lines.push(
    "",
    "## Style properties",
    "",
    "`style` accepts a declaration string (`style=\"a: b; c: d\"`) or an object map (`style={{ a: \"b\" }}`). Static `style` attributes are validated at compile time; unknown keys report `APUS_STYLE_UNKNOWN`. `apus style-manifest` prints this table as JSON.",
    "",
    "| Property | Syntax | Example |",
    "|---|---|---|"
  );
  for (const prop of manifest) {
    lines.push(`| \`${prop.name}\` | \`${codeCell(prop.syntax)}\` | \`${codeCell(prop.example)}\` |`);
  }
  lines.push("", "## CLI", "");
  for (const command of cli) {
    const signature = ["apus", command.subcommand, ...command.positionals].join(" ");
    let line = `- \`${signature}\``;
    if (command.flags.length > 0) {
      line += ` — ${command.flags.map((flag) => `\`${flag}\``).join(", ")}`;
    }
    lines.push(line);
  }
  lines.push("", "## Known limitations", "");
  for (const limitation of LIMITATIONS) {
    lines.push(`- ${limitation}`);
  }
  lines.push("");
  return `${lines.join("\n")}`;
}

function buildOutputs() {
  const compilerSource = readText("packages/apus-compiler/src/compiler.mjs");
  const runtimeSource = readText("packages/apus-runtime/src/runtime.js");
  const dtsSource = readText("packages/apus-runtime/src/index.d.ts");
  const apusJsSource = readText("crates/apus-js/src/lib.rs");
  const mainRsSource = readText("crates/apus-cli/src/main.rs");

  const manifest = loadStyleManifest();
  const interfaces = parseInterfaces(dtsSource);
  const intrinsics = parseIntrinsics(compilerSource, interfaces);
  const blocks = extractExportBlocks(runtimeSource);
  const intrinsicTags = new Set(intrinsics.map((intrinsic) => intrinsic.tag));
  const components = [];
  for (const block of blocks) {
    if (block.kind !== "function" || intrinsicTags.has(block.name)) continue;
    const fields = interfaces.get(`${block.name}Props`);
    if (fields) components.push({ name: block.name, props: fields });
  }

  const apiMd = buildMarkdown({
    manifest,
    intrinsics,
    components,
    runtimeExports: parseRuntimeExports(blocks),
    hostGlobals: parseHostGlobals(runtimeSource, apusJsSource),
    bridges: parseHostBridges(blocks),
    cli: parseCliUsage(mainRsSource),
  });

  const names = manifest.flatMap((prop) => [
    prop.name,
    ...[...prop.syntax.matchAll(/alias: ([a-z-]+)/g)].map((match) => match[1]),
  ]);
  const styleObjectMatch = dtsSource.match(/export interface StyleObject\s*\{([\s\S]*?)\n\}/);
  if (!styleObjectMatch) throw new Error("cannot locate StyleObject interface in index.d.ts");
  const declared = [
    ...new Set(
      [...styleObjectMatch[1].matchAll(/^\s*"?([a-z][a-z-]*)"?\?:/gm)].map((match) => match[1])
    ),
  ].sort();
  const expected = [...new Set(names)].sort();
  if (declared.join(",") !== expected.join(",")) {
    throw new Error(
      `index.d.ts StyleObject keys (${declared.join(", ")}) do not match the style manifest (${expected.join(", ")})`
    );
  }
  const styleJson = `${JSON.stringify(names, null, 2)}\n`;
  return { apiMd, styleJson, manifestCount: manifest.length };
}

const args = new Set(process.argv.slice(2));
const { apiMd, styleJson, manifestCount } = buildOutputs();

if (args.has("--check")) {
  const drifted = [];
  if (!existsSync(API_PATH) || readFileSync(API_PATH, "utf8") !== apiMd) drifted.push("API.md");
  if (!existsSync(STYLE_JSON_PATH) || readFileSync(STYLE_JSON_PATH, "utf8") !== styleJson) {
    drifted.push("packages/apus-compiler/src/style-properties.json");
  }
  if (drifted.length > 0) {
    console.error(
      `[api-surface] drift detected in ${drifted.join(", ")}. Run \`node scripts/api-surface.mjs\` to regenerate.`
    );
    process.exit(1);
  }
  console.log(`[ok] api surface check passed (${manifestCount} style properties, ${apiMd.split("\n").length - 1} lines)`);
  process.exit(0);
}

writeFileSync(API_PATH, apiMd, "utf8");
writeFileSync(STYLE_JSON_PATH, styleJson, "utf8");
console.log(
  `[ok] generated API.md (${apiMd.split("\n").length - 1} lines) and style-properties.json (${manifestCount} properties)`
);
