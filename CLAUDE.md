# Apus repo instructions

Cross-project rules and skills live in `../CLAUDE.md` and `../.claude/skills/`. Apus verification lives in `.claude/skills/verify-apus/`.

## Mandatory gate

Run before declaring any Apus change complete:

```bash
node scripts/check.mjs           # arch layering, deps allowlist, cargo test, clippy -D warnings
node scripts/check.mjs --smoke   # also verifies TSX -> IR -> layout -> software render -> PNG
```

## Directory README contract

Requirements and non-obvious contracts live in each directory's own `README.md` (`crates/apus-*/README.md`, `packages/*/README.md`), replacing deprecated `docs/` as modules mature. Keep each `README.md` terse and update it in place (including via `/correct`):
- Requirements and boundaries: what this module guarantees and explicitly does not own.
- Invariants and contracts: rules not readable from code (index units, ownership, surface or thread lifetime, error semantics).
- Verification: exact command to prove this module's behavior.
- Unencodable pitfalls: only judgment rules that cannot yet be enforced by types, tests, or `scripts/check.mjs`.

Never restate struct fields, function signatures, file trees, or dependencies that `Cargo.toml`, `package.json`, and `src/` already show.

## Comment policy

Enforced via `/no-comments`. Keep only:
1. Legal or license headers.
2. `// SAFETY:` invariants on `unsafe` blocks.
3. Proven external platform, driver, or engine quirks we cannot reshape (Win32, Android, Vulkan, QuickJS).
4. Public API contract doc comments (`///` or JSDoc) stating caller obligations not obvious from types.
5. Style-only formatter escapes (`rustfmt::skip`, `prettier-ignore`).

Delete everything else (narration, banners, commented-out code, workaround justifications) and fix the underlying code defect.

## Hard boundaries

- `apus-gpu` Vulkan backend creates surfaces from raw handles via `cfg(windows)` and `cfg(android)`. Never depend on `apus-platform`.
- Shaders compile to SPIR-V on the Rust side (no external `glslc` or `dxc`).
- `apus-ir` and `apus-render` carry no browser, DOM, or CSS-engine semantics. `apus-render` consumes `RenderScene` and `DisplayList` only.
- Text offsets are UTF-8 bytes internally and UTF-16 at the TS boundary. Grapheme cluster snapping lives in text and edit core.
- Throwaway prototypes go in `../tmp/spike-<topic>/`, never inside `crates/` or `packages/`.
