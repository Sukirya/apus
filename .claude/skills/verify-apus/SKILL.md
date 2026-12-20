---
name: verify-apus
description: >
  Drive the real Apus pipeline (compiler, layout, headless renderer, and later
  Win32/Vulkan window + offscreen capture) and capture proof artifacts (PNG,
  stats, layout/semantic dumps). Use for /verify-apus or before declaring any
  Apus runtime, layout, style, compiler, or rendering change done.
---

# Verify Apus

Proves Apus behavior against real artifacts instead of relying on "it compiles" or unit tests alone.

## Doctor (run first when anything looks off)

```bash
node apus/scripts/check.mjs --arch-only
cargo --version && node --version
```

Confirms crate layering, dependency allowlist, and toolchain availability before driving the pipeline.

## Drive: headless pipeline (available now)

Runs the full structural gate (arch, deps, cargo test, clippy -D warnings) and executes the real `TSX -> QuickJS-NG -> layout -> software raster -> PNG` path:

```bash
node apus/scripts/check.mjs --smoke
```

Scripted interaction flags for `render-js`: `--click x,y`, `--drag x1,y1,x2,y2` (press → move → release), `--wheel x,y,dy`, `--type <text>`, `--key <enter|newline|backspace|delete|left|right|up|down|home|end|escape>`, `--wait <ms>`.

```bash
# Chat interactions: caret placement, Enter send + SSE/demo stream, drag text selection, draggable scrollbar, multiline input
cargo run --manifest-path apus/Cargo.toml -p apus-cli -- render-js apus/target/verify/smoke/chat.js --width 1180 --height 780 --click 500,715 --type "你好" --key enter --wait 900 --out apus/target/verify/chat-interaction/send.png --stats
cargo run --manifest-path apus/Cargo.toml -p apus-cli -- render-js apus/target/verify/smoke/chat.js --width 1180 --height 780 --drag 360,276,480,276 --out apus/target/verify/chat-interaction/select.png --stats
cargo run --manifest-path apus/Cargo.toml -p apus-cli -- render-js apus/target/verify/smoke/chat.js --width 900 --height 420 --drag 894,80,894,190 --out apus/target/verify/chat-interaction/scrollbar.png --stats
```

To drive a custom TSX fixture into an isolated evidence folder:

```bash
mkdir -p apus/target/verify/<run-id>
node apus/packages/apus-compiler/src/cli.mjs <input.tsx> apus/target/verify/<run-id>/app.js
cargo run --manifest-path apus/Cargo.toml -p apus-cli -- render-js apus/target/verify/<run-id>/app.js --width 760 --height 500 --out apus/target/verify/<run-id>/out.png --stats
```

## Drive: Vulkan offscreen and Win32 window (available now)

Offscreen Vulkan 1.3 render + PNG readback (compare visually against software output):

```bash
cargo run --manifest-path apus/Cargo.toml -p apus-cli -- render-js apus/target/verify/smoke/chat.js --backend vulkan --width 760 --height 500 --out apus/target/verify/vulkan-slice/chat-vulkan.png --stats
```

Automated Win32 swapchain, resize, and idle-zero-frame check (also runs inside `node apus/scripts/check.mjs`):

```bash
cargo test --manifest-path apus/Cargo.toml -p apus-gpu -p apus-platform
```

## Drive: QuickJS-NG reactive runtime + Vulkan (available now)

Unit tests for `@apus/runtime`, `apus-runtime`, and `apus-js`:

```bash
node apus/packages/apus-runtime/src/runtime.test.mjs
cargo test --manifest-path apus/Cargo.toml -p apus-runtime -p apus-js
```

Interactive Win32 + Vulkan + QuickJS-NG counter window:

```bash
cargo run --manifest-path apus/Cargo.toml -p apus-cli -- run-js apus/examples/counter-app.js --stats
```

Offscreen scripted click capture (before/after PNG):

```bash
cargo run --manifest-path apus/Cargo.toml -p apus-cli -- render-js apus/examples/counter-app.js --backend vulkan --width 720 --height 320 --click 130,220 --click 250,220 --out apus/target/verify/runtime-slice/counter-clicked.png --stats
```

## Drive: Full TSX -> QuickJS-NG -> Vulkan vertical slice (available now)

Compile `examples/counter.tsx` with the TypeScript Compiler API + Apus TSX transformer and launch the live Win32 + Vulkan window:

```bash
node apus/packages/apus-compiler/src/cli.mjs apus/examples/counter.tsx apus/target/verify/tsx-slice/counter.js
cargo run --manifest-path apus/Cargo.toml -p apus-cli -- run-js apus/target/verify/tsx-slice/counter.js --stats
```

Offscreen scripted click + wheel capture from compiled TSX (verifies row/col/overlay/scroll):

```bash
cargo run --manifest-path apus/Cargo.toml -p apus-cli -- render-js apus/target/verify/tsx-slice/counter.js --backend vulkan --width 760 --height 460 --click 230,215 --click 430,215 --wheel 200,350,110 --out apus/target/verify/tsx-slice/vertical-slice-overlay-scroll.png --stats
```

Release benchmark (frame time, memory breakdown, threading model):

```bash
cargo build --release --manifest-path apus/Cargo.toml -p apus-cli
apus/target/release/apus.exe bench apus/target/verify/tsx-slice/counter.js --width 760 --height 460 --frames 60
```

## Visual and output evidence standards

1. Inspect the PNG: open the rendered PNG with the `Read` tool (visual inspection) whenever layout, style, text, or rendering changed. A valid PNG header alone does not prove pixels are right.
2. Keep evidence on disk: write proof artifacts under `apus/target/verify/<run-id>/` (gitignored). Never delete evidence during cleanup.
3. Verify real numbers: check `--stats` output (node count, draw command count, timings, working set). For perf claims, run release build via `/benchmark-check`.
4. Update this skill as slices land: when the Windows vertical slice lands (Win32 and Vulkan window, pointer click, resize and DPI, offscreen capture, idle-zero-frame check), add its exact launch, drive, and idle-check commands here in the same change.
