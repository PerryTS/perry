# Start-up and code layout

For work on the compiler's link step and on what a program does before its first line. It covers
programs that need no runtime, the two steps in which the built-in objects are created, and the
order of the runtime's functions in the file. What a user can set is in [Size, speed and
memory](../cli/performance.md).

## Tiny programs

A program that only prints constant texts is compiled without the runtime, on native 64-bit Linux
and macOS, and for `--target web` and `--target wasi --wasi-preview 1` from any host.

The compiler reads the original syntax tree and accepts only empty statements, constant texts,
constants and templates made of them, and direct calls of `console.log` or `console.error` with one
constant text. Anything else takes the normal way: an import, a loop, a function, an alias of
`console`, dead code too. Host, plugin and library builds, other targets, `define`, custom runtime
features, and diagnostics that need the normal code generation also take the normal way.

The result contains its texts and a small output helper, linked with the C library of the system. It
has no heap, no collector and no event loop. An empty program does not even have the helper.

The helper still writes as Node.js does: bytes unchanged, each stream in order, partial writes and
signals handled, errors ignored. A pipe can be full. The helper then waits, and goes on with the
other stream in the meantime.

`-v` prints the chosen path or the reason against it, and `--keep-intermediates` keeps `.tiny.ll`,
`.tiny.o` and the output helper. To check:

```sh
cargo test --profile perry-dev -p perry --bin perry -- tiny_program --test-threads=1
python3 scripts/test/verify_tiny_program.py /absolute/path/to/perry /absolute/path/to/results
```

### On WebAssembly

The program is a module of a few hundred bytes that imports `fd_write`, or nothing when it prints
nothing. `wasm-ld` alone links it, without a C compiler and without the runtime. For `--target web`,
the page gets a small `perry-host.js` with that one import, so it also runs in browsers without
JSPI. An interrupted write is repeated and any other error is ignored. `--target wasi` components
always contain the runtime.

## The built-in objects are created in two steps {#realm-population}

Creating every global at start costs memory that most programs do not use. So a static read of a
core global creates only the core built-ins. Looking at the global object, or at a built-in outside
the core, creates the rest. If that comes first, everything is created in one pass. Both ways give
the same objects in the same order.

- The second step holds `DOMException`, `Event`, `CustomEvent`, `MessageEvent`, `AbortController`
  and `AbortSignal`. When the runtime itself makes one of these, it creates the family first.
- `EventTarget` is in the core because `Performance` inherits from it. `Response`, `WebSocket`,
  `URL`, `URLSearchParams`, `SubtleCrypto` and `Storage` are there too.
- The lists in the source decide the step of each row at compile time. Every kept copy of the global
  object is a GC root.
- `PERRY_REALM_TWO_PHASE=0`, set while compiling, creates everything in one pass. It is part of the
  cache key.

On Linux the code of the second step is in a section of its own, `.perry_tail`, behind the program's
code. It makes the file larger, and what it saves depends on the built-ins that a program uses.

## The runtime's default order

Most programs run only a small part of the runtime's code. Left alone, those functions lie all over
the file, and most of the file ends up in memory. So a Linux build places the functions that
ordinary programs run at the front, the most used first. This changes only the layout.

- `PERRY_HOT_TEXT_ORDER=off` turns it off.
- `--function-order`, a recording of your own program, replaces it.
- The list is `crates/perry/src/commands/compile/link/hot_text_order.txt`.
  `scripts/build/hot_text_order.py relist --perry target/release/perry` remakes it from the
  checked-in corpus (`scripts/build/hot_text_order/corpus.txt`: start-up and idle programs, then a
  fixed sample of the parity suites), recorded under callgrind; compiling a program never needs
  valgrind or a profile. `scripts/build/hot_text_order.py check` fails when the list no longer
  matches the runtime (a listed function was renamed, or the smoke program or one of the corpus's
  start-up and idle programs executes too much runtime code outside the ordered run).
- The program's own start code is ordered without a profile: every module's initializer, evaluation
  record, string and literal setup and body, the program entry, and the functions they call directly
  form one run (native code right behind the runtime's ordered run, JS bodies at the front of the JS
  text), instead of lying in every module's stretch of the text. An async or generator function
  among them brings its body: the state machine its closure runs, whose first state runs when the
  function is called. When a new helper adds an isolated first-touch page, its key can be added
  beside related helpers without re-recording the list. Compare warm peak RSS and instructions with
  the unchanged order to verify the placement.
- GNU ld and lld on Linux by default. On macOS / iOS / tvOS / watchOS / visionOS the same list can
  be passed to ld64 (or ld64.lld) as an `-order_file` of exact symbol names resolved from the
  runtime archives: opt-in with `PERRY_HOT_TEXT_ORDER=on`. Windows, WebAssembly, Android and
  HarmonyOS builds are unchanged.

The same link script carries a default order for the runtime's read-only data: the `.rodata` and
`.data.rel.ro` sections (tables, vtables, constant strings) that ordinary programs read are placed
at the front of their output sections, so the data pages a program touches are packed as well.

- `PERRY_HOT_DATA_ORDER=off` turns this off.
- The list is `crates/perry/src/commands/compile/link/hot_data_order.txt`, one hash-free key per
  data section: its symbol, or for an unnamed constant a digest of its bytes and relocations.
  `scripts/build/hot_data_order.py` records it (valgrind's lackey, every load) and builds it, and
  its `check` command is the gate, as for the text list.
- Native glibc Linux executables only. With GNU ld the `.rodata` half needs x86-64's default script
  (`-z separate-code`); it adds at most one page of alignment padding in front of `.eh_frame_hdr`.
  Merged sections (`.rodata.str1.1`, `.rodata.cst16`) are pooled by the linker and not ordered.

## How a recorded order is applied

| Platform | Method |
|---|---|
| Linux, GNU ld | The linker script collects ranked generated sections and native runtime function sections at the start of `.text`, with ordinary ELF alignment. |
| Linux and Android, lld | The same sections plus `--symbol-ordering-file`. |
| macOS and iOS, ld64 | `-order_file` with the list; Mach-O names add the leading `_`. |
| Windows, WebAssembly | Not applied. |

An ordered Linux program makes one bounded call at start: only complete 2 MiB pages inside the
selected code are eligible for huge pages, and a shorter prefix returns at once.

## JSON without the parser

A program that only writes JSON does not contain the parser. `JSON.stringify`, `JSON.isRawJSON` and
the `%j` format keep the writer; the parser is reached through slots that its installer fills.

`JSON.parse`, `JSON.rawJSON`, `require` of a JSON file at run time, and a JSON method called by a
computed name keep the parser. So does anything whose code the compiler cannot see: a built-in
module, UI, plugins, workers, data imports, addons, dynamic code, and `JSON` or the global object
used as a value.
