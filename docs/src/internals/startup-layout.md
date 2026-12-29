# Start-up and code layout

For work on the compiler's link step and on what a program does before its first line. It covers
programs that need no runtime, the two steps in which the built-in objects are created, and the
order of the runtime's functions in the file. What a user can set is in
[Size, speed and memory](../cli/performance.md).

## Tiny programs

A program that only prints constant texts is compiled without the runtime, on native 64-bit Linux
and macOS, and for `--target web` and `--target wasi --wasi-preview 1` from any host.

A proof over the original, unfolded AST admits only empty statements, literal
string expressions, immutable constant strings/templates, and direct calls to
the unshadowed builtin `console.log` or `console.error` with one constant string.
The evaluator keeps UTF-16 until final output encoding, including surrogate pairs
formed across template substitutions. It bounds analysis depth and stored
constant data; exceeding either bound uses normal compilation.

Every unproven construct uses the normal compiler/runtime. This includes imports,
exports, unknown calls, console aliases or mutation, computed access, functions,
classes, loops, objects, promises, timers, exceptions, and lifecycle APIs. Dead
code is checked too. A synchronous allocating loop still needs the normal GC.
Host/plugin/library modes, other cross targets, source defines, custom runtime features,
and diagnostics requiring normal HIR/codegen also keep the normal pipeline.

The specialized executable links its constant data and a small native output
helper against the host C library. It contains no Perry runtime archive, managed
heap, GC initialization or root registration, mimalloc, class tables, promises,
or JS event-loop machinery. Empty programs need no output helper at all.
The ordinary host C compiler/linker is required, as for native linking generally.

The helper preserves byte output, final newlines, per-stream order, partial writes,
EINTR, broken pipes and ignored console write errors. Files and terminals use
synchronous writes. Pipes/sockets can fill: two stack cursors retain positions
in the immutable output table and wait for writability without blocking progress
on the other stream. This bounded I/O drain cannot execute JS callbacks or create
new work. It is necessary to preserve Node's independent stdout/stderr behavior;
removing the JS event loop does not mean ignoring backpressure.

`-v` prints the chosen path or the reason against it, and `--keep-intermediates` keeps
`.tiny.ll`, `.tiny.o` and the output helper. To check:

```sh
cargo test --profile perry-dev -p perry --bin perry -- tiny_program --test-threads=1
python3 scripts/test/verify_tiny_program.py /absolute/path/to/perry /absolute/path/to/results
```

### On WebAssembly

The wasm specialization is a core module of a few hundred bytes. It imports
`wasi_snapshot_preview1.fd_write`, or nothing when the program prints nothing,
and is linked by `wasm-ld` alone, so it needs neither a C compiler nor the wasm
runtime archive. A `--target web` directory carries the same `index.html` and a
`perry-host.js` of under 2 KB that implements that one import, so the page also
runs in browsers without JSPI. Writes follow the runtime's console on wasm:
an interrupted write is retried and any other write error is ignored.
`--target wasi` components always link the runtime.

## Realm population

Native compilation enables two-phase realm population by default. A static read
of a core global initializes the core builtins; observing the global object or
a builtin outside the core completes the realm. If the first access requires
the complete realm, the runtime populates it in one pass. Both entries refer to
the same global object, and each retained copy is registered as a GC root.

The deferred Web families are `DOMException`, `Event`, `CustomEvent`,
`MessageEvent`, `AbortController`, and `AbortSignal`. Their constructors and
prototypes use the same birth routines and property order in either phase.
Runtime-created objects materialize their intrinsic family before exposing it.
`EventTarget` stays in the core because `Performance` inherits from it;
`Storage` and its global accessors also stay in the core. `Response`, `WebSocket`,
`URL`, `URLSearchParams`, and `SubtleCrypto` stay in phase A while their prototype
surfaces and property order need Node parity work.

Population rows derive their phase and sealing eligibility from the canonical
lists at compile time. Completing a realm reads those flags without matching
each constructor name again or calling sealing helpers for ineligible families.
Population passes borrowed name bytes to the descriptor installer instead of
allocating temporary owned copies of the static names.

To compile with one-pass population throughout, set the compiler environment:

```sh
PERRY_REALM_TWO_PHASE=0 perry compile app.ts -o app
```

`off` and `false` also disable two-phase population. This is a compile-time
setting and participates in the compilation cache key; setting it when launching
an already compiled executable does not select another population strategy.
The one-pass executable omits the two-phase runtime path.

On Linux, the two-phase population occupies a separate tail section after the
program's generated text. This keeps that code out of the common runtime text
layout. It adds executable bytes, so memory gains depend on which builtins the
program observes. Compare warm peak RSS and startup instructions on the same
workload when assessing the tradeoff.

## The runtime's default order

Without `--function-order`, a Linux build still orders the runtime: the
compiler carries a list of the runtime functions that ordinary programs
execute, the most widely used first, and the link places those at the front
of the text. Only about a quarter of the linked runtime code ever runs, and
unordered it is spread over nearly the whole text, so most of the binary ends
up resident; with the order the pages a program touches are packed together.
The program's own code and its instructions are unchanged, and nothing is
added to the binary: only the layout differs.

- `PERRY_HOT_TEXT_ORDER=off` keeps the unordered layout.
- `--function-order` (a recording of your program) replaces the default order.
- The list is `crates/perry/src/commands/compile/link/hot_text_order.txt`.
  `scripts/build/hot_text_order.py relist --perry target/release/perry` remakes it
  from the checked-in corpus (`scripts/build/hot_text_order/corpus.txt`: start-up
  and idle programs, then a fixed sample of the parity suites), recorded
  under callgrind on the perry build machine; compiling a program never needs
  valgrind or a profile. `scripts/build/hot_text_order.py check` fails when the list
  no longer matches the runtime (a listed function was renamed, or the smoke
  program or one of the corpus's start-up and idle programs executes too much
  runtime code outside the ordered run).
- The program's own start code is ordered without a profile: every module's
  initializer, evaluation record, string and literal setup and body, the
  program entry, and the functions they call directly form one run (native
  code right behind the runtime's ordered run, JS bodies at the front of the
  JS text), instead of lying in every module's stretch of the text. An async
  or generator function among them brings its body: the state machine its
  closure runs, whose first state runs when the function is called.
  When a new helper adds an isolated first-touch page, its key can be added
  beside related helpers without re-recording the list. Compare warm peak
  RSS and instructions with the unchanged order to verify the placement.
- GNU ld and lld on Linux by default. On macOS / iOS / tvOS / watchOS /
  visionOS the same list can be passed to ld64 (or ld64.lld) as an
  `-order_file` of exact symbol names resolved from the runtime archives:
  opt-in with `PERRY_HOT_TEXT_ORDER=on`, because its effect on Apple's 16 KiB
  pages has not been measured. Windows, WebAssembly, Android and
  HarmonyOS builds are unchanged.

The same link script carries a default order for the runtime's read-only
data: the `.rodata` and `.data.rel.ro` sections (tables, vtables, constant
strings) that ordinary programs read are placed at the front of their output
sections, so the data pages a program touches are packed as well.

- `PERRY_HOT_DATA_ORDER=off` keeps the previous data layout (the text order
  has its own switch).
- The list is `crates/perry/src/commands/compile/link/hot_data_order.txt`, one
  hash-free key per data section: its symbol, or for an unnamed constant a
  digest of its bytes and relocations. `scripts/build/hot_data_order.py` records it
  (valgrind's lackey, every load) and builds it, and its `check` command is
  the gate, as for the text list.
- Native glibc Linux executables only. With GNU ld the `.rodata` half needs
  x86-64's default script (`-z separate-code`); it adds at most one page of
  alignment padding in front of `.eh_frame_hdr`. Merged sections
  (`.rodata.str1.1`, `.rodata.cst16`) are pooled by the linker and not
  ordered.

Linux links place the two-phase realm population in `.perry_tail`, after
`perry_js_text`, independently of the hot-text order switch. Each tail function
has its own input section so unused functions can be discarded. A program
compiled with `PERRY_REALM_TWO_PHASE=0` links no tail section. See
[Realm population](#realm-population) for the
default and its compile-time override.

## How a recorded order is applied

| Platform | Method |
|---|---|
| Linux, GNU ld | The linker script collects ranked generated sections and native runtime function sections at the start of `.text`, with ordinary ELF alignment. |
| Linux and Android, lld | The same sections plus `--symbol-ordering-file`. |
| macOS and iOS, ld64 | `-order_file` with the list; Mach-O names add the leading `_`. |
| Windows, WebAssembly | Not applied. |

An ordered Linux program makes one bounded call at start: only complete 2 MiB pages inside the
selected code are eligible for huge pages, and a shorter prefix returns at once.

## JSON in normal programs

Direct `JSON.stringify` (including replacers and spacing), `JSON.isRawJSON`,
and `%j` formatting select serialization and its GC cache roots independently
of parsing. The parser and lazy-array materializers are reached through slots
filled by the JSON engine installer. The common root scanner visits stringify
caches directly and parser caches through an engine-installed slot; generic TLS
cache initialization remains independent of this selection.

Direct parsing, runtime JSON-file `require`, `JSON.rawJSON`, and computed
native JSON methods retain the engine. Native-module imports, UI/plugin programs, workers, and data imports
also retain it conservatively: their return adapters and callbacks can parse
JSON without a JavaScript parse call. A JSON namespace used as a value, an escaped global
object, supported dynamic code, or native-addon access retains the full JSON
namespace and engine conservatively. Worker images contribute their installers
to the process-wide union, and each thread registers cache roots during GC
initialization. This uses the existing installer symbols on native and wasm
runtime targets.
