#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const APUS_ROOT = resolve(SCRIPT_DIR, "..");

const ALLOWED_INTERNAL_DEPS = {
  "apus-gpu": [],
  "apus-text": [],
  "apus-style": [],
  "apus-layout": ["apus-style", "apus-text"],
  "apus-render": ["apus-gpu", "apus-text"],
  "apus-anim": [],
  "apus-runtime": [
    "apus-gpu",
    "apus-text",
    "apus-style",
    "apus-layout",
    "apus-render",
    "apus-anim",
  ],
  "apus-js": ["apus-gpu", "apus-text", "apus-runtime"],
  "apus-platform": ["apus-gpu", "apus-text"],
  "apus-cli": [
    "apus-gpu",
    "apus-text",
    "apus-style",
    "apus-layout",
    "apus-render",
    "apus-anim",
    "apus-runtime",
    "apus-js",
    "apus-platform",
  ],
};

function run(cmd, args, opts = {}) {
  return execFileSync(cmd, args, {
    cwd: APUS_ROOT,
    encoding: "utf8",
    stdio: opts.capture ? ["ignore", "pipe", "pipe"] : "inherit",
    ...opts,
  });
}

function loadAllowlist() {
  const path = join(APUS_ROOT, "deps-allowlist.json");
  const raw = JSON.parse(readFileSync(path, "utf8"));
  return {
    cargo: new Set(Object.keys(raw.cargo ?? {})),
    cargoDev: new Set(Object.keys(raw.cargoDev ?? {})),
    npm: new Set(Object.keys(raw.npm ?? {})),
  };
}

function validateCargoGraph(packages, workspaceNames, allowlist) {
  const errors = [];

  for (const pkg of packages) {
    if (!workspaceNames.has(pkg.name)) continue;

    const allowedInternal = ALLOWED_INTERNAL_DEPS[pkg.name];
    if (!allowedInternal) {
      errors.push(
        `[arch] Workspace crate "${pkg.name}" is missing from ALLOWED_INTERNAL_DEPS in scripts/check.mjs (register its layer before adding it).`
      );
      continue;
    }
    const allowedSet = new Set(allowedInternal);

    for (const dep of pkg.dependencies) {
      const isInternal = workspaceNames.has(dep.name) || dep.name.startsWith("apus-");
      if (isInternal) {
        if (!allowedSet.has(dep.name)) {
          const hint =
            pkg.name === "apus-render" && dep.name === "apus-style"
              ? " (apus-render consumes DisplayList/RenderScene only, never apus-style)"
              : dep.name === "apus-platform"
                ? " (runtime/render/layout/gpu must stay window-system-free for headless verification)"
                : "";
          errors.push(
            `[arch] Forbidden internal dependency: ${pkg.name} -> ${dep.name}${hint}. Allowed: [${allowedInternal.join(", ")}]`
          );
        }
        continue;
      }

      const isDev = dep.kind === "dev";
      const permitted = isDev
        ? allowlist.cargo.has(dep.name) || allowlist.cargoDev.has(dep.name)
        : allowlist.cargo.has(dep.name);
      if (!permitted) {
        const section = isDev ? "cargoDev" : "cargo";
        errors.push(
          `[deps] Unlisted external Cargo dependency "${dep.name}" in ${pkg.name} (kind=${dep.kind ?? "normal"}). Add it with justification to apus/deps-allowlist.json under "${section}", or remove it.`
        );
      }
    }
  }

  return errors;
}

function validateNpmPackages(allowlist) {
  const errors = [];
  const packagesDir = join(APUS_ROOT, "packages");
  if (!existsSync(packagesDir)) return errors;

  for (const entry of readdirSync(packagesDir)) {
    const pkgJsonPath = join(packagesDir, entry, "package.json");
    if (!existsSync(pkgJsonPath)) continue;
    const pkg = JSON.parse(readFileSync(pkgJsonPath, "utf8"));
    for (const field of ["dependencies", "devDependencies", "peerDependencies"]) {
      const deps = pkg[field] ?? {};
      for (const name of Object.keys(deps)) {
        if (name.startsWith("@apus/") || name.startsWith("apus-")) continue;
        if (!allowlist.npm.has(name)) {
          errors.push(
            `[deps] Unlisted external npm dependency "${name}" in packages/${entry}/package.json (${field}). Add it with justification to apus/deps-allowlist.json under "npm", or remove it.`
          );
        }
      }
    }
  }
  return errors;
}

function checkArchAndDeps() {
  const metadataJson = run("cargo", ["metadata", "--no-deps", "--format-version", "1"], {
    capture: true,
  });
  const metadata = JSON.parse(metadataJson);
  const workspaceIds = new Set(metadata.workspace_members);
  const workspacePackages = metadata.packages.filter((p) => workspaceIds.has(p.id));
  const workspaceNames = new Set(workspacePackages.map((p) => p.name));
  const allowlist = loadAllowlist();

  const errors = [
    ...validateCargoGraph(workspacePackages, workspaceNames, allowlist),
    ...validateNpmPackages(allowlist),
  ];

  if (errors.length > 0) {
    for (const e of errors) console.error(e);
    return false;
  }

  console.log(
    `[ok] arch & deps check passed (${workspacePackages.length} crates verified, ${allowlist.cargo.size} external cargo deps, ${allowlist.npm.size} external npm deps)`
  );
  return true;
}

function verifySmokePng(pngOut, width, height) {
  const bytes = readFileSync(pngOut);
  const pngSig = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  const sigOk = pngSig.every((b, i) => bytes[i] === b);
  if (!sigOk || bytes.length < 100) {
    throw new Error(`Smoke PNG invalid at ${pngOut} (${bytes.length} bytes)`);
  }
  const actualWidth = bytes.readUInt32BE(16);
  const actualHeight = bytes.readUInt32BE(20);
  if (actualWidth !== width || actualHeight !== height) {
    throw new Error(`Smoke PNG dimensions ${actualWidth}x${actualHeight}, expected ${width}x${height}`);
  }
  return statSync(pngOut).size;
}

function runSmoke() {
  const outDir = join(APUS_ROOT, "target", "verify", "smoke");
  mkdirSync(outDir, { recursive: true });
  const jsOut = join(outDir, "chat.js");
  const pngOut = join(outDir, "chat.png");
  const baseJsOut = join(outDir, "base-parity.js");
  const basePngOut = join(outDir, "base-parity.png");

  run("node", [
    join("packages", "apus-compiler", "src", "cli.mjs"),
    join("examples", "chat.tsx"),
    jsOut,
  ]);

  run("cargo", [
    "run",
    "--quiet",
    "-p",
    "apus-cli",
    "--",
    "render-js",
    jsOut,
    "--width",
    "760",
    "--height",
    "500",
    "--out",
    pngOut,
    "--stats",
  ]);

  const size = verifySmokePng(pngOut, 760, 500);
  console.log(`[ok] smoke pipeline passed (${pngOut}, 760x500, ${size} bytes)`);

  run("node", [
    join("packages", "apus-compiler", "src", "cli.mjs"),
    join("examples", "base-parity.tsx"),
    baseJsOut,
  ]);

  run("cargo", [
    "run",
    "--quiet",
    "-p",
    "apus-cli",
    "--",
    "render-js",
    baseJsOut,
    "--width",
    "1120",
    "--height",
    "760",
    "--out",
    basePngOut,
    "--stats",
  ]);

  const baseSize = verifySmokePng(basePngOut, 1120, 760);
  console.log(`[ok] smoke base parity passed (${basePngOut}, 1120x760, ${baseSize} bytes)`);
}

function runSelfTest() {
  const fakeWorkspace = new Set(Object.keys(ALLOWED_INTERNAL_DEPS));
  const emptyAllow = { cargo: new Set(), cargoDev: new Set(), npm: new Set() };

  const renderStyleViolation = validateCargoGraph(
    [{ name: "apus-render", dependencies: [{ name: "apus-style", kind: null }] }],
    fakeWorkspace,
    emptyAllow
  );
  if (renderStyleViolation.length !== 1 || !renderStyleViolation[0].includes("never apus-style")) {
    throw new Error("self-test failed: expected apus-render -> apus-style rejection");
  }

  const runtimePlatformViolation = validateCargoGraph(
    [{ name: "apus-runtime", dependencies: [{ name: "apus-platform", kind: null }] }],
    fakeWorkspace,
    emptyAllow
  );
  if (runtimePlatformViolation.length !== 1 || !runtimePlatformViolation[0].includes("headless")) {
    throw new Error("self-test failed: expected apus-runtime -> apus-platform rejection");
  }

  const unlistedDepViolation = validateCargoGraph(
    [{ name: "apus-style", dependencies: [{ name: "serde", kind: null }] }],
    fakeWorkspace,
    emptyAllow
  );
  if (unlistedDepViolation.length !== 1 || !unlistedDepViolation[0].includes("deps-allowlist.json")) {
    throw new Error("self-test failed: expected unlisted external dep rejection");
  }

  console.log("[ok] self-test passed (3/3 violation classes caught)");
}

const args = new Set(process.argv.slice(2));

if (args.has("--self-test")) {
  runSelfTest();
  process.exit(0);
}

if (!checkArchAndDeps()) {
  process.exit(1);
}

if (args.has("--arch-only")) {
  process.exit(0);
}

run("node", [join("scripts", "api-surface.mjs"), "--check"]);

run("cargo", ["test", "--workspace"]);
run("cargo", ["fmt", "--all", "--check"]);
run("cargo", ["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]);
run("node", [join("packages", "apus-runtime", "src", "runtime.test.mjs")]);
run("node", [join("packages", "apus-compiler", "src", "compiler.test.mjs")]);
run("node", [join("packages", "apus-base", "src", "base.test.mjs")]);

if (args.has("--smoke")) {
  runSmoke();
}
