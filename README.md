# Apus

跨平台原生 UI 框架与运行平台（Rust 与 TS 包）。

## 目录

- `crates/`: Rust workspace（`apus-cli`、`apus-runtime`、`apus-js`、`apus-gpu`、`apus-render`、`apus-layout`、`apus-style`、`apus-text`、`apus-anim`、`apus-platform`）
- `packages/`: TS 侧包（`apus-compiler`、`apus-runtime`、`apus-base`）
- `examples/`: 示例
- `API.md`: `@apus/runtime` 生成的能力清单（JSX 组件、运行时 API、宿主全局、样式属性表、CLI），由 `node scripts/api-surface.mjs` 生成并由 `--check` 检查漂移

## 当前状态

Windows 纵向切片与原型页面可运行：TSX 编译（类型检查、模块打包、source map、HMR）→ QuickJS-NG → 布局（Flex + 基础 Grid）→ CPU tile 软件光栅（可选原生计算协处理器加速大阴影与图片缩放）→ Win32 窗口。`@apus/base` 提供无样式组件原语。当前只推进 Apus，rya-ui 与 yuki 保持占位。

```bash
node scripts/check.mjs --smoke
```

开发期热重载窗口：`cargo run -p apus-cli -- dev examples/chat.tsx`。

各模块边界与验证命令见 `crates/*/README.md` 与 `packages/*/README.md`。
