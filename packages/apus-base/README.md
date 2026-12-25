# @apus/base

## Boundaries

- Headless, unstyled TSX primitives composed exclusively from `@apus/runtime` public exports (`View`, `Portal`, `Show`, `Text`, `signal`, `createContext`, `useContext`, `effect`, `onCleanup`).
- Never imports compiler internals, host bridges, or other `@apus/*` packages, and contains no `class=` literals; consumers own all visual styling at call sites (compiled `class` specs or `style`).

## Contracts

- Exports `Button`, `Checkbox`, `Switch`, `Tabs` (`TabsList`/`TabsTrigger`/`TabsContent`), `Dialog` (`DialogTrigger`/`DialogContent`/`DialogClose`), `Popover` (`PopoverTrigger`/`PopoverContent`), `DropdownMenu` (`DropdownMenuTrigger`/`DropdownMenuContent`/`DropdownMenuItem`), `Select` (`SelectTrigger`/`SelectValue`/`SelectContent`/`SelectItem`), and `Tooltip`.
- Every interactive root carries `role`, `aria-*`, and `data-state`/`data-disabled`/`data-highlighted` attributes; state transitions are driven by `data-*` variants or `aria-*` on the node itself.
- Controlled (`value`/`checked`/`open`) and uncontrolled (`defaultValue`/`defaultChecked`/`defaultOpen`) modes both work; `onValueChange`/`onCheckedChange`/`onOpenChange` receive the next value and fire for both modes.
- Keyboard contracts: `Enter`/`Space` activate buttons, toggles, triggers, and items; `Escape` closes Dialog/Popover/DropdownMenu/Select/Tooltip; Tabs and DropdownMenu support arrows, `Home`, and `End`; Select opens with arrows/`Enter` and moves through enabled items skipping disabled ones.
- Dialog traps focus inside its content, restores focus to the previous node on close, closes on backdrop press (`event.target === event.currentTarget`) and Escape; Popover/DropdownMenu/Select/Tooltip close on outside pointer down via their root wrapper's `onPointerDownOutside`.
- `Select` is compound: `SelectItem` registers label/value/focusable element with `SelectValue` so the selected label is available even while the listbox is closed and hidden via inline `display: none`.
- Tooltip currently opens on focus, click, or Enter/Space and closes on blur, outside press, or Escape because the engine exposes focus/pointer/key events but not pointer-enter/leave.
- Component children are passed lazily by the compiler for custom components; components forward `children` through spread/JSX so content mounts only when the runtime resolves it.

## Verification

```bash
node packages/apus-base/src/base.test.mjs
node packages/apus-compiler/src/cli.mjs examples/base-parity.tsx target/verify/wave4/base-parity.js
cargo run -p apus-cli -- render-js target/verify/wave4/base-parity.js --width 1120 --height 760 --out target/verify/wave4/base-parity.png --dump-tree target/verify/wave4/base-parity-tree.json --stats
```
