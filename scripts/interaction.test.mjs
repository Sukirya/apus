import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { bundleTsx } from "../packages/apus-compiler/src/compiler.mjs";

const dir = "target/verify/interaction";
function compile(name, width, height, source = "examples", ...flags) {
  const output = dir + "/" + name;
  execFileSync(process.execPath, ["packages/apus-compiler/src/cli.mjs", source + "/" + name + ".tsx", output + ".js", ...flags]);
  return (expectedError, ...actions) => {
    const result = spawnSync("cargo", ["run", "-q", "-p", "apus-cli", "--", "render-js", output + ".js",
      "--width", String(width), "--height", String(height), "--out", output + ".png", ...actions], { encoding: "utf8" });
    assert.equal(result.status, expectedError ? 1 : 0, result.stderr);
    if (expectedError) assert.match(result.stderr, expectedError);
  };
}

test("a new desktop project type-checks and its icon controls invoke Rust commands", async t => {
  mkdirSync(dir, { recursive: true });
  const project = mkdtempSync(dir + "/starter ") + "/Daybook";
  execFileSync(process.execPath, ["scripts/create-app.mjs", project]);
  execFileSync(process.execPath, ["packages/apus-compiler/node_modules/typescript/bin/tsc", "-p", project + "/frontend"]);
  const { code, diagnostics } = bundleTsx(project + "/frontend/src/main.tsx", { autoMount: true });
  assert.deepEqual(diagnostics, []);
  const ops = [], requests = [];
  globalThis.__apus_commit = batch => ops.push(...batch);
  globalThis.__apus_desktop = (...args) => requests.push(args);
  t.after(() => { delete globalThis.__apus_commit; delete globalThis.__apus_desktop; });
  const runtime = new URL("../packages/apus-runtime/src/runtime.js", import.meta.url);
  await import("data:text/javascript;base64," + Buffer.from(code.replace("@apus/runtime", runtime.href)).toString("base64"));
  const reply = async (name, payload, rows, code = "") => {
    const [id, ...request] = requests.shift();
    assert.deepEqual(request, ["invoke", name, payload]);
    globalThis.__apus_desktop_result(id, code, rows);
    await new Promise(resolve => setImmediate(resolve));
  };
  const dispatch = (label, event, value = {}) => {
    const { id } = ops.findLast(o => o.op === "setAria" && o.key === "label" && o.value === label);
    globalThis.__apus_dispatch(ops.findLast(o => o.id === id && o.event === event).handler, value);
  };
  await reply("list", "", "Plan");
  const focused = () => ops.findLast(o => o.op === "setData" && o.key === "focused")?.value;
  dispatch("Task", "focus");
  assert.equal(focused(), "");
  dispatch("Task", "blur");
  assert.equal(focused(), null);
  dispatch("Task", "input", "Launch");
  dispatch("Add", "click");
  await reply("add", "Launch", "Launch\nPlan");
  dispatch("Complete Launch", "click");
  await reply("complete", "Launch", "Plan");
  assert.ok(ops.some(o => o.text === "Today · 1 remaining"));
  dispatch("Task", "input", "Plan");
  dispatch("Add", "click");
  await reply("add", "Plan", "Task already exists", "COMMAND_ERROR");
  assert.ok(ops.some(o => o.text?.includes("Task already exists")));
});

test("styled controls switch themes and update a keyed list on a narrow viewport", () => {
  const render = compile("review-queue", 390, 440);
  const dump = dir + "/review-queue.json";
  render(null, "--key", "tab", "--key", "enter", "--expect", "text=#32",
    "--click-on", "aria-label=深色模式", "--expect", "aria-label=浅色模式",
    "--click-on", "aria-label=完成第一项", "--click-on", "aria-label=完成第一项",
    "--expect", "text=全部检查已完成", "--dump-tree", dump);
  const nodes = JSON.parse(readFileSync(dump, "utf8"));
  assert.ok(!nodes.some(n => n.text?.startsWith("#3")));
});

test("IME preview paints at the caret without editing, cancel restores and commit is one edit", () => {
  const render = compile("ime", 340, 140, "scripts");
  const focus = ["--click-on", "data-testid=editor", "--type", "A👩‍💻", "--key", "left"];
  const pending = [...focus, "--ime-preedit", "zh", "--ime-preedit", "zhong", "--key", "enter",
    "--expect", "text=Edits 1=A👩‍💻", "--expect", "text=Sent="];
  function snapshot(stage, actions, value, display) {
    const base = dir + "/ime-" + stage;
    render(null, ...actions, "--dump-commands", base + ".json", "--dump-tree", base + "-tree.json");
    const tree = JSON.parse(readFileSync(base + "-tree.json", "utf8"));
    assert.equal(tree.find(n => n.kind === "input").text, value);
    const commands = JSON.parse(readFileSync(base + ".json", "utf8"));
    assert.ok(commands.some(c => c.type === "Text" && c.text === display), display);
    copyFileSync(dir + "/ime.png", base + ".png");
    return readFileSync(base + ".png");
  }
  const initial = snapshot("initial", focus, "A👩‍💻", "A👩‍💻");
  assert.notDeepEqual(snapshot("preview", pending, "A👩‍💻", "Azhong👩‍💻"), initial);
  assert.deepEqual(snapshot("cancel", [...pending, "--ime-cancel"], "A👩‍💻", "A👩‍💻"), initial);
  const replace = [...focus, "--key", "select-all", "--ime-preedit", "zhong"];
  snapshot("selection", replace, "A👩‍💻", "zhong");
  render(null, ...replace, "--ime-commit", "中", "--expect", "text=Edits 2=中");
  const commit = [...pending, "--ime-commit", "中文", "--expect", "text=Edits 2=A中文👩‍💻"];
  snapshot("commit", [...commit, "--key", "enter", "--expect", "text=Sent=A中文👩‍💻"], "A中文👩‍💻", "A中文👩‍💻");
  render(null, ...commit, "--key", "undo", "--expect", "text=Edits 3=A👩‍💻");
});

test("selectors follow portal changes, focus and edits in a single render", () => {
  const render = compile("primitives", 1000, 900, "examples", "--source-locations");
  const dump = dir + "/tree.json";
  render(null, "--click-on", "role=button", "--expect", "aria-label=Counter popover", "--expect", "role=dialog",
    "--click-on", "text=Close", "--click-on", "data-testid=draft", "--type", "a=b", "--expect", "text=a=b",
    "--dump-tree", dump, "--dump-layout", dir + "/primitives.json");
  const nodes = JSON.parse(readFileSync(dump, "utf8"));
  const draft = nodes.find(n => n.data?.testid === "draft");
  assert.equal(draft.text, "a=b");
  const layout = JSON.parse(readFileSync(dir + "/primitives.json", "utf8"));
  const source = readFileSync("examples/primitives.tsx", "utf8").split(/\r?\n/);
  const line = source.findIndex(row => row.includes("<Input"));
  const location = "./primitives.tsx:" + (line + 1) + ":" + (source[line].indexOf("<Input") + 1);
  assert.equal(draft.data["apus-source"], location);
  assert.equal(layout.find(n => n.id === draft.id).source, location);
  assert.ok(!nodes.some(n => n.role === "dialog"));
});

test("ambiguous, hidden and covered targets fail at the responsible step", () => {
  const render = compile("counter", 520, 460, "examples", "--source-locations");
  render(/step 1: ambiguous.*counter[.]tsx:[0-9]+:[0-9]+.*counter[.]tsx:[0-9]+:[0-9]+/, "--expect", "text=0");
  render(/step 1: no in-viewport match/, "--click-on", "text=Close");
  render(/step 2: cannot click/, "--click-on", "text=Overlay", "--click-on", "text=Status");
});

test("10k measured messages retain visible rows during streaming and history prepend, then follow again", () => {
  const render = compile("history", 400, 320, "scripts");
  const stream = ["--click-on", "text=Stream"];
  const actions = [];
  function snapshot(stage, ...steps) {
    actions.push(...steps);
    const path = dir + "/history-" + stage + ".json";
    render(null, ...actions, "--dump-layout", path);
    const layout = JSON.parse(readFileSync(path, "utf8"));
    const rows = layout.filter(n => n.text?.startsWith("Message "));
    assert.ok(rows.length <= 15, "mounted history exceeds viewport and overscan");
    return {
      scroll: layout.find(n => n.scroll_y > 0).scroll_y,
      visible: rows.filter(({ rect }) => rect.y < 240 && rect.y + rect.h > 0),
      bottom(text) {
        const { y, h } = layout.find(n => n.text === text).rect;
        return y + h;
      },
    };
  }
  const pinned = snapshot("pinned", ...stream, ...stream, ...stream);
  assert.equal(pinned.bottom("Reply 3"), 240);
  const reading = snapshot("reading", "--wheel", "100,120,-79");
  assert.ok(reading.scroll < pinned.scroll && reading.visible.length > 4);
  const growing = snapshot("growing", ...Array(14).fill(stream).flat());
  assert.ok(growing.bottom("Reply 17") > 240);
  assert.deepEqual(growing.visible, reading.visible);
  const older = snapshot("older", "--click-on", "text=Prepend");
  assert.equal(older.scroll - growing.scroll, 500 * 32);
  assert.deepEqual(older.visible, reading.visible);
  const resumed = snapshot("resumed", "--wheel", "100,120,5000", ...stream);
  assert.equal(resumed.bottom("Reply 18"), 240);
});

test("virtual time fires timers on their deadlines and samples native transitions", () => {
  const render = compile("clock", 240, 100, "scripts");
  const dump = dir + "/clock.json";
  const steps = ["--expect", "text=start 0", "--advance", "39", "--expect", "text=tick 20",
    "--advance", "11", "--expect", "text=tick 40"];
  function sample(red, ...actions) {
    render(null, ...actions, "--dump-commands", dump);
    const cmds = JSON.parse(readFileSync(dump, "utf8"));
    assert.deepEqual(cmds.find(cmd => cmd.type === "FillRect")?.color, [red, 0, 0, 255]);
    return readFileSync(dir + "/clock.png");
  }
  render(null, "--advance", "0", "--expect", "text=ready 0");
  render(/step 2: virtual time stalled/, "--click-on", "text=Loop", "--advance", "0");
  sample(0, ...steps);
  const split = sample(100, ...steps, "--advance", "50", "--expect", "text=nested 55");
  assert.deepEqual(sample(100, "--advance", "100", "--expect", "text=nested 55"), split);
  sample(200, "--advance", "150");
  render(/cannot mix/, "--wait", "1", "--advance", "1");
});
