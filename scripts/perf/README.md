# Apus performance checks

## Fixed-size text update A/B

In each of two isolated source copies, place the same `scripts/perf/layout-frame.rs` at `crates/apus-cli/src/bin/layout-frame.rs`. From each copy run `cargo build --release --locked -p apus-cli --bin layout-frame` with separate target directories and identical build settings. Keep the scene, fonts and all unrelated sources identical. From the original checkout run

    node scripts/perf/layout-ab.mjs PATH_TO_A_EXE PATH_TO_B_EXE

The runner alternates A and B for five rounds. Each process warms up 20 frames and measures 101 clicks changing a single cell in a 1,001-node grid. Timings cover dispatch through clipped software rasterization and disposal of the previous display list. Window presentation is excluded. Every frame must match a fresh full render in text, geometry, command count and pixels. The runner checks reference checksums across processes. The ranges are the minimum and maximum of five per-process medians.

## Windows resource sampling

Run in PowerShell from the repository root. The test binary runs directly so the sampler follows the process that owns QuickJS and the UI tree.

~~~powershell
$bin = cargo test --locked -p apus-js --test long_list --no-run --message-format=json |
  ForEach-Object { $_ | ConvertFrom-Json } |
  Where-Object { $_.target.name -eq 'long_list' -and $_.executable } |
  Select-Object -ExpandProperty executable
$env:APUS_LIST_ROUNDS = '5'
./scripts/perf/stability.ps1 -Program $bin -ArgumentList @('--ignored','--exact','scroll_through_long_list') -WarmupSeconds 5 -DurationSeconds 600 -IntervalSeconds 1 -UntilExit -OutputPath target/final-stability.json
~~~

With `-UntilExit` the deadline is a timeout. Without it, sampling stops the launched process after the specified duration. Inspect the series across repeated traversals. Private bytes include allocator retention, and a bounded sample does not establish leak freedom. This test excludes the window and GPU.

## Native and JS measurements

Run from the repository root with Node 24. The JS list and Markdown checks remain in run.mjs.

~~~sh
node --test scripts/perf/native.test.mjs scripts/perf/run.test.mjs
cargo build --locked --release -p apus-cli
node scripts/perf/native.mjs
~~~

Use --release <target-directory> for a separately built release. Rebuild after source changes. To also time five full Rust builds, run `node scripts/perf/native.mjs --rust` instead. Each build uses a fresh private Cargo target under scripts/perf and runs the resulting executable. Only the current iteration's directory is removed. Cargo downloads and OS caches may affect wall time. Prime dependencies before measuring.

The JSON contains five independent process samples, medians and min-max ranges. compileWallMs includes Node startup, TSX compilation and file writes. bundleMs is the compiler's internal bundle timer. Each native sample reports medians over 61 forced layouts, display lists and CPU rasterizations at 1920x1080. Frame timing excludes JS startup, presentation and PNG output. Windows reports the process working set after rendering and lifetime peak in KiB. Other platforms can report memoryAvailable=false.

Each sample checks the showcase bundle, 292 nodes, stage timings and a separate nonuniform PNG render. Duplicate benchmark fields fail the run. All five runs must agree on the nonzero checksum of the final frame's complete pixel buffer. The JSON stores this u64 once as a top-level decimal string in `checksum` to preserve every digit. Only numeric measurements enter the summaries. Review the node count when changing the scene. The PNG check is not a visual golden test.

A single configuration is inconclusive. For comparisons alternate matched Release builds A/B at least five times per side on the same idle host with equivalent cache state. Check stage costs and end-to-end relevance. Treat differences below run spread as unmeasurable and unknown bottlenecks as inconclusive.
