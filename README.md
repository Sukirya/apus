# Apus

跨平台原生 UI 框架与运行平台（Rust 与 TS 包）。

## 目录

- `crates/`: Rust workspace
- `packages/`: TS 侧包（`apus-compiler`、`apus-runtime`）
- `examples/`: 示例
- `API.md`: 生成的能力清单（内建 JSX 元素、运行时 API、宿主全局、样式属性表、CLI），由 `node scripts/api-surface.mjs` 生成并由 `--check` 检查漂移

## 当前状态

Windows 纵向切片与聊天页原型可运行：TSX 编译（类型检查 + source map）→ QuickJS-NG → 布局（Flex + 基础 Grid）→ 软件光栅 / Vulkan → Win32 窗口。当前只推进 Apus，rya-ui 与 yuki 保持占位。

```bash
node scripts/check.mjs --smoke
```

各模块边界与验证命令见 `crates/*/README.md` 与 `packages/*/README.md`。
