# @apus/compiler

## Boundaries

- Transforms Apus TSX (`.tsx`) into ES2022 modules targeting `@apus/runtime` using the TypeScript Compiler API (`typescript`).
- Never embeds browser DOM or React runtime semantics; intrinsic elements are `<view>` and `<text>`, and PascalCase components follow run-once initialization.

## Invariants

- Dynamic `<text>` expressions and dynamic intrinsic `style` expressions are wrapped in zero-arg getters (`() => ...`) so `@apus/runtime` binds fine-grained effects only to changed sites.
- Event handlers (`onClick`, etc.) are passed through directly without reactive wrapping.
- Syntax/parse diagnostics are returned structurally (`{ code, message, line, column }`) and cause `src/cli.mjs` to exit non-zero without emitting output.

## Verification

```bash
node packages/apus-compiler/src/compiler.test.mjs
node packages/apus-compiler/src/cli.mjs examples/counter.tsx target/verify/tsx-slice/counter.js
```
