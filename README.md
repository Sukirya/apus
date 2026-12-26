# Apus

跨平台原生 UI 框架与运行平台（Rust 与 TS 包）。

## 创建 Windows 应用

准备 Node.js、Bun、Rust 和 MSVC 构建工具。在 Apus 根目录执行以下命令。已有编译器依赖时可跳过第一行。

```powershell
bun install --cwd packages/apus-compiler
node scripts/create-app.mjs ../Daybook
Set-Location ../Daybook
cargo run -- --dev
```

目标目录必须尚未创建。目录名包含空格或中文时，可显式指定英文应用名，如 `node scripts/create-app.mjs "../我的任务" Daybook`。生成的工程引用本地 Apus 源码，开发期间请保持两个目录的相对位置。

Daybook 是独立的 Rust 工程。`src/main.rs` 启动 [apus-app](crates/apus-app/README.md) 并注册命令。`src/tasks.rs` 负责查询、添加和完成任务，数据仅保存在内存中。开发模式下，编辑 `frontend/src/main.tsx` 可热更新界面并保留 Rust 任务列表。修改 Rust 代码后需重新运行 Cargo。

前端可以直接导入本地 SVG、PNG，编译器会将资源打包进应用。图标组件支持 `size`、`color` 和 `class`。

```tsx
import { Text } from "@apus/runtime";
import { Plus } from "@apus/icons";
import { Button } from "@apus/base/button";

<Button class="flex-row items-center gap-2 px-4 py-2 rounded-lg bg-[#00695c]" aria-label="添加" onPress={add}>
  <Plus size={16} color="#ffffff" />
  <Text class="text-white">添加</Text>
</Button>
```

在生成的 Daybook 目录中执行以下命令。Bun 脚本直接调用对应的 Cargo 命令。

| Cargo 命令 | Bun 脚本 | 用途 |
| --- | --- | --- |
| `cargo run` | — | 运行嵌入前端的调试版应用 |
| `cargo run -- --dev` | `bun run dev` | 启动窗口并监听前端变更 |
| `cargo run -- --preview` | `bun run preview` | 将初始画面保存到 `dist/preview.png` |
| `cargo run -- --check` | — | 无窗口初始化并检查 UI 是否挂载 |
| `cargo build --release` | `bun run build` | 生成 `target/release/daybook.exe` |

首次构建需要获取 Rust 依赖。`build.rs` 调用 Node.js 运行 `frontend/build.mjs`，使用本地 Apus 编译器打包前端。发布时只需复制生成的 exe，运行时和前端代码已嵌入。可在 PowerShell 中运行 `.\target\release\daybook.exe --check` 验证发布版，成功时退出码为 0。`--dev` 和 `--preview` 仅在调试构建中启用。

## 目录

- `crates/`: Rust workspace（`apus-cli`、`apus-runtime`、`apus-js`、`apus-gpu`、`apus-render`、`apus-layout`、`apus-style`、`apus-text`、`apus-anim`、`apus-platform`）
- `packages/`: TS 侧包（`apus-compiler`、`apus-runtime`、`apus-base`）
- `examples/`: 示例
- `API.md`: `@apus/runtime` 生成的能力清单（JSX 组件、运行时 API、宿主全局、样式属性表、CLI），由 `node scripts/api-surface.mjs` 生成并由 `--check` 检查漂移

## 当前状态

Windows 纵向切片与原型页面可运行：TSX 编译（类型检查、模块打包、source map、HMR）→ QuickJS-NG → 布局（Flex + 基础 Grid）→ CPU tile 软件光栅（可选原生计算协处理器加速大阴影与图片缩放）→ Win32 窗口。`@apus/base` 提供无样式组件原语。应用可以自行定义样式，也可以选用官方设计系统 rya-ui 的 Apus 实现 `@rya-ui/apus`。

```bash
node scripts/check.mjs --smoke
```

### 回归验证

`--smoke` 在 Windows 和 Ubuntu CI 中运行交互、像素和性能检查。下列命令从仓库根目录执行。

- `node scripts/interaction.test.mjs` 验证弹层、输入、重名和遮挡，并用一万条变高消息检查流式回复跟随、手动上翻、补入历史后的阅读位置和返回底部后的跟随。布局快照保存在 `target/verify/interaction/`。选择器与断言语义见 [CLI](crates/apus-cli/README.md)。
- 先运行 `cargo build -p apus-cli`，再运行 `node scripts/visual/run.mjs`。软件渲染用无字体样例比较 1× 和 1.5× 下的初始、点击及滚动状态。失败时查看 `scripts/visual/artifacts/` 中的实际截图与差异图。确认变更符合预期后用 `node scripts/visual/run.mjs --update` 更新并审阅基准图。
- `node scripts/perf/run.mjs --out target/baseline.json` 保存本机基线，文件必须尚不存在。`node scripts/perf/run.mjs --baseline target/baseline.json --max-regression-pct 30` 比较同一台机器和相同 Node 版本下的中位耗时。测试覆盖 JS 虚拟列表和流式 Markdown 解析，不含原生布局与绘制。CI 检查挂载行数、操作数、内容正确性和复用情况，按平台归档耗时，避免共享机器的负载波动触发失败。

开发期热重载窗口：`cargo run -p apus-cli -- dev examples/chat.tsx`。

各模块边界与验证命令见 `crates/*/README.md` 与 `packages/*/README.md`。
