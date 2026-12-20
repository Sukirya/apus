# Apus

跨平台原生 UI 框架与运行平台（Rust 与 TS 包）。

## 目录

- `crates/`: Rust workspace（见 `../docs/adr/0001-repo-layout.md` §5）
- `packages/`: TS 侧包（`apus-compiler`、`apus-runtime`）
- `examples/`: 示例
- `../docs/`: 跨项目设计文档（位于父目录）

## 当前状态

Phase 0 完成，最小链路（TSX 到 IR JSON、布局、软件光栅、PNG）可用。当前只推进 Apus（见 `../docs/roadmap.md`），rya-ui 与 yuki 保持占位。

```bash
node scripts/check.mjs --smoke
```

详见 `../docs/feasibility-report.md` 与 `../docs/adr/`。
