import { copyFileSync, cpSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const sdk = fileURLToPath(new URL("../", import.meta.url));
const [destination, appName, ...extra] = process.argv.slice(2);
if (!destination || extra.length) throw new Error("Usage: node scripts/create-app.mjs <new-directory> [AppName]");
const dir = resolve(destination);
const name = appName ?? basename(dir);
if (!/^[a-zA-Z][a-zA-Z0-9_-]*$/.test(name)) throw new Error("Provide an AppName like MyApp as the second argument");
const frontend = resolve(dir, "frontend");
const local = file => (relative(frontend, resolve(sdk, file)) || ".").replaceAll("\\", "/");
const json = (file, value) => writeFileSync(resolve(dir, file), JSON.stringify(value, null, 2) + "\n");
mkdirSync(dir);
cpSync(resolve(sdk, "templates/starter"), frontend, { recursive: true });
const desktop = resolve(sdk, "templates/desktop");
cpSync(resolve(desktop, "src"), resolve(dir, "src"), { recursive: true });
copyFileSync(resolve(desktop, "build.rs"), resolve(dir, "build.rs"));
copyFileSync(resolve(sdk, "Cargo.lock"), resolve(dir, "Cargo.lock"));
const host = relative(dir, resolve(sdk, "crates/apus-app")).replaceAll("\\", "/");
const manifest = readFileSync(resolve(desktop, "Cargo.toml"), "utf8")
  .replace('"apus-desktop"', JSON.stringify(name.toLowerCase()))
  .replace('"../../crates/apus-app"', () => JSON.stringify(host));
writeFileSync(resolve(dir, "Cargo.toml"), manifest);
json("frontend/package.json", { private: true, type: "module", sdk: local(".") });
json("package.json", {
  name: name.toLowerCase(), private: true,
  scripts: { dev: "cargo run -- --dev", build: "cargo build --release", preview: "cargo run -- --preview" },
});
const paths = {};
for (const pkg of ["runtime", "icons", "base", "chat"]) {
  const ext = pkg === "runtime" ? "d.ts" : pkg === "chat" ? "ts" : "tsx";
  paths["@apus/" + pkg] = [local("packages/apus-" + pkg + "/src/index." + ext)];
}
paths["@apus/base/*"] = [local("packages/apus-base/src/*")];
json("frontend/tsconfig.json", {
  compilerOptions: { target: "ES2022", module: "ESNext", moduleResolution: "bundler", jsx: "preserve",
    strict: true, skipLibCheck: true, noEmit: true, paths },
  include: ["src", local("packages/apus-compiler/src/project.d.ts")],
});
writeFileSync(resolve(dir, ".gitignore"), "dist/\ntarget/\n");
console.log("Created " + dir + "\nRun cargo run, cargo run -- --dev or cargo build --release in this directory.");
