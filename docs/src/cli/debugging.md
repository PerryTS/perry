# Source-level Debugging (`--debug-symbols`)

`perry compile --debug-symbols` (or `PERRY_DEBUG_SYMBOLS=1`) emits a DWARF
**line table** that maps the generated machine code back to lines of your
TypeScript source. Any DWARF debugger — lldb (Xcode, VS Code's
[CodeLLDB](https://marketplace.visualstudio.com/items?itemName=vadimcn.vscode-lldb)),
gdb — can then stop at `file.ts:line` breakpoints and show where a program
is in the TypeScript source when it stops or crashes.

```bash
perry compile app.ts -o app --debug-symbols
lldb ./app
(lldb) breakpoint set --file app.ts --line 12
(lldb) run
```

On macOS the compiler also runs `dsymutil`, writing `app.dSYM` next to the
binary. Apple's linker does not copy debug info into the executable, and the
intermediate objects it would otherwise point at are deleted after linking, so
keep the `.dSYM` beside the binary (lldb finds it there by UUID).

On Windows (MSVC targets) the same line information is emitted as CodeView
into the PDB instead of DWARF. This path is not validated on Windows yet.

## Xcode

Add a build rule (or a Run Script phase) that compiles your `.ts` with
`--debug-symbols` into the product the scheme runs, e.g.

```bash
/path/to/perry compile "$SCRIPT_INPUT_FILE" -o "$BUILT_PRODUCTS_DIR/app" --debug-symbols
```

Open the `.ts` file in Xcode and click in the gutter to set breakpoints.

## VS Code (CodeLLDB)

```json
{
  "type": "lldb",
  "request": "launch",
  "name": "Debug Perry binary",
  "program": "${workspaceFolder}/app",
  "preLaunchTask": "perry: compile --debug-symbols"
}
```

Breakpoints set in the `.ts` editor bind once the binary is loaded.

## What is and is not covered

This is a first slice — **lines and function frames only**:

- Lines are recorded where an expression carries a source position — calls,
  `new`, and property reads. A line holding only arithmetic on locals has no
  code of its own in the table; debuggers slide a breakpoint on it to the next
  line that does.
- **Variables cannot be inspected** yet (no DWARF variable/type info). Stepping
  and backtraces work; `frame variable` shows nothing useful.
- Function frames are named by their generated symbol (`perry_fn_<module>__<name>`).
- The optimizer still runs, so stepping can jump between lines the way it does
  in any optimized native build.

## Runtime diagnostic knobs (instrumented build only)

The print-, trace- and verify-only run-time variables below are read only by the
instrumented runtime (the `perry_diagnostics` cfg: `scripts/build_instr_runtime.sh`
builds those `_instr` archives, and a compile with `PERRY_GC_INSTRUMENTS=1`
links them; `cargo test --profile dev` builds have them too). A release binary does not
read them and links none of their reporting code, so setting one there does nothing.

`PERRY_REJECTION_DIAG`,
`PERRY_MT_PROFILE`,
`PERRY_FAMILY_DIAG`,
`PERRY_BIGINT_MIX_DIAG`,
`PERRY_DEBUG`,
`PERRY_DISPATCH_DIAG`,
`PERRY_EH_TRACE`,
`PERRY_ERROR_STACK_DIAG`,
`PERRY_GC_VERIFY_ARRAY_HOLES`,
`PERRY_GC_STACKMAP_TRACE`,
`PERRY_PLAN_DIAG`,
`PERRY_PROBE_DIAG`,
`PERRY_THENABLE_VERIFY`,
`PERRY_TRACE_ASYNC`,
`PERRY_UNCAUGHT_BACKTRACE`,
`PERRY_SOURCE_READ_LOG`,
`PERRY_GROWING_STRINGS` and
`PERRY_ITER_BT`.

[Environment variables for work on Perry](../contributing/environment-variables.md) says
what each one does.
