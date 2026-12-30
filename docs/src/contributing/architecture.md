# Architecture

How a TypeScript file becomes a program, and which crate does which part. Read it before your first
change to Perry; the rules for crates are in [Crate policy](crate-policy.md).

## From source to program

```text
TypeScript
  → syntax tree        perry-parser (SWC)
  → HIR                perry-hir
  → rewritten HIR      perry-transform: async functions, generators, inlining
  → facts              perry-wpfacts: what each value can be, over the whole program
  → LLVM IR, object    perry-codegen
  → link               the linker of the system, with perry-runtime, perry-stdlib and the bindings in use
```

The driver of these steps is `crates/perry/src/commands/compile/`. To see what one step made:

```bash
cargo run -- file.ts --trace hir --focus fnName   # the HIR of one function
cargo run -- file.ts --trace llvm                 # the LLVM IR, in .perry-trace/llvm/
```

## The crates

`workspace-architecture.json` says in one sentence what each crate is, why it is separate, and on
which platforms it works. This prints it as a table, with the dependencies:

```bash
python3 scripts/check/workspace_architecture.py --markdown
```

Where to start reading:

| Subject | Place |
|---|---|
| Lowering of a syntax construct | `crates/perry-hir/src/lower/` |
| Code of one module | `crates/perry-codegen/src/codegen/`, with `expr/`, `stmt/` and `lower_call/` beside it |
| What the compiler proves about values | [Program facts](../internals/program-facts.md) |
| Values, objects, the heap | `crates/perry-runtime/`, [Memory model](../internals/memory-model.md) |
| Node.js modules | `crates/perry-stdlib/` and the `perry-ext-*` bindings |
| Public API list, used by the compiler and by the reference | `crates/perry-api-manifest/` |
| Widgets | `crates/perry-ui-<platform>/`, `crates/perry-ui-apple/` for what Apple platforms share |
| The web target | [UI on the web target](../internals/web-ui.md) |

Three ideas explain most of the runtime:

- **A JavaScript value is one 64-bit word.** Numbers are plain doubles; everything else is a tag
  with a pointer or a small payload. Where a type is proved, the compiler uses the native value
  instead. [Memory model](../internals/memory-model.md) has the tags.
- **The collector frees what it cannot reach, and moves nothing.** It finds a pointer on the stack of
  a native target by itself. A pointer that is only in a Rust container or a static needs a root, or
  its object is freed. Read [the rooting invariant](../internals/gc-rooting-invariant.md) before you
  keep one.
- **One event loop per thread.** Turnloop runs timers, sockets and files. Tokio is not used, and CI
  refuses it.

## Adding a widget

1. Create it in `crates/perry-ui-macos/src/widgets/` and call `register_widget(view)`.
2. Export `perry_ui_<widget>_create` from `crates/perry-ui-macos/src/lib.rs`.
3. Add the method to the tables of `crates/perry-dispatch/`, and the call in
   `crates/perry-codegen/src/lower_call/native/native_ui_widgets_branch.rs` if it needs its own
   code.
4. Change `crates/perry-hir/src/lower/` only if the widget has methods.
5. Do the same for the other platforms, or say in [More widgets](../ui/more-widgets.md) where it is
   missing.

## Optional data of the runtime

Locale data is large, so it is behind features of `perry-runtime`. The data is in `perry-intl-data`;
its README has the versions and how to regenerate it.

| Feature | Adds | In a program |
|---|---|---|
| `intl-datetime` | Date ranges, date styles, day periods | if it uses `Intl.DateTimeFormat` |
| `intl-display-names` | Names of languages, regions, scripts and currencies; the percent patterns of `Intl.NumberFormat` | if it contains the name `DisplayNames` |
| `intl-collation` | Sorting rules of each language | if it contains the name `localeCompare` or `Collator` |
| `intl-full-data` | All of formatting, and word segmentation by dictionary | only in a runtime you build with it |

A program that reaches `DisplayNames` only through dynamic code does not get the names: `of` then
returns its `fallback`. One that reaches `localeCompare` that way compares by an approximate order
of letters.
