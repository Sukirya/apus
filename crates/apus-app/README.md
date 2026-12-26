# apus-app

`apus-app` 为 Rust 应用提供原生窗口、前端运行时和命令处理接口。按[创建 Windows 应用](../../README.md#创建-windows-应用)生成 Daybook 后，工程根目录的 `Cargo.toml` 通过本地路径依赖此 crate。

## 从 TSX 到可执行文件

Cargo 执行 `build.rs` 时，Node.js 运行 `frontend/build.mjs`，按 `frontend/package.json` 中的 `sdk` 路径加载编译器，将 `frontend/src/main.tsx` 及其依赖打包为 `OUT_DIR/app.js`。`src/main.rs` 用 `include_str!` 嵌入该文件，并把命令交给 `src/tasks.rs` 中的任务列表处理。

```rust
const FRONTEND: &str = include_str!(concat!(env!("OUT_DIR"), "/app.js"));

let mut tasks = tasks::Tasks::new();
let app = apus_app::App::new(FRONTEND).on_command(move |name, payload| tasks.invoke(name, payload));
```

前端通过 `@apus/runtime` 的 `desktop.invoke(name, payload)` 调用 Rust，返回 `Promise<string>`。命令名和参数都是字符串。示例的 `list` 查询任务，`add` 添加标题，`complete` 按标题移除任务。三者成功时都返回用换行符分隔的最新任务列表。

`on_command` 回调在宿主线程同步执行，应避免长时间阻塞。回调返回 `Result<String, String>`，返回 `Err` 时前端收到错误码 `COMMAND_ERROR`。

## 运行与验证

以下命令在生成的应用根目录执行。命令行参数由模板的 `src/main.rs` 解析。

| 命令 | 宿主行为 |
| --- | --- |
| `cargo run` | `app.run()` 打开窗口并运行嵌入的前端。 |
| `cargo run -- --dev` | `app.dev(entry)` 监听 TSX 入口，热更新时保留 Rust 命令处理器及其状态。 |
| `cargo run -- --preview` | `app.preview(480, 520)` 返回 PNG 字节，由模板写入 `dist/preview.png`。 |
| `cargo run -- --check` | `app.check()` 无窗口执行初始化命令并确认 UI 根节点已挂载。 |
| `cargo test` | 运行 `src/tasks.rs` 中的任务命令测试。 |

模板只在启用调试断言时处理 `--dev` 和 `--preview`。运行 `cargo build --release` 后，可用 `.\target\release\daybook.exe --check` 验证发布版初始化。
