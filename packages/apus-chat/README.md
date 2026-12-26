# @apus/chat

Only structured data can create an artifact block. Supply kind 'artifact', id, mimeType and source. RichContent calls the optional renderArtifact callback on mount and on block replacement. Return a native node ID or undefined to display the source as monospace text. Use immutable replacements and register resource cleanup with onCleanup. The application chooses allowed content types and owns preview isolation. Markdown and HTML strings never select this callback.

Use one markdownStream() per message. Pass each decoded text delta to the returned function and publish the returned snapshot to RichContent through a reactive blocks getter. Completed blocks keep their identity. The open line, fenced code block or table may change as more text arrives. Business data can supply RichBlock values directly with unique stable string IDs. Treat snapshots as immutable.

The parser handles one paragraph per line, single-level inline marks, standalone images, pipe tables, task rows and triple-backtick fences. Inline dollar formulas support simple fractions, scripts, roots and a small symbol set. Bars and tool blocks come from structured data. This is a chat subset. HTML stays text. Links go to onLink and images require an application-approved resolveImage mapping. Register trusted tool renderers by name on the component. Never evaluate model output.

VirtualFor uses itemHeight as the estimate. Supply a stable key and enable measureItems for wrapping rows. heightFor can provide estimates before mounting. Save onScroll.scrollY for initialScrollY on remount. The list owns the vertical spacing between rows, so include padding in row heights. Prepending history preserves the first visible key and its pixel offset. A positive restored offset starts detached from bottom tracking.

Fenced code keeps completed groups of 32 lines across snapshots. RichContent updates the active group and reads the full text lazily for copying. Directly supplied code blocks still use the same string field. Tables share completed groups of 32 rows and materialize the rows array on demand. Table cells update in place while their row keeps the same column count.

Run node packages/apus-runtime/src/chat.test.mjs and cargo test -p apus-js --test virtual_chat from the repo root. The rich-chat example runs in node scripts/check.mjs --smoke.
