# Memory Model

Perry compiles TypeScript directly to native code via LLVM, but JavaScript is a managed language: closures escape, objects outlive scopes, cycles exist. This page explains how Perry reconciles "native binary" with "garbage-collected language" — the value representation, the heap layout, how the GC finds roots, and how LLVM-generated code cooperates with the collector.

JavaScript heap objects use tracing GC. Rust runtime components may separately use reference-counted ownership; that is not the JavaScript heap collector.

For the heap, collections, roots, barriers, controls and tests, see
[Garbage collector](garbage-collector.md).

## Class evaluation ownership

A computed symbol method or accessor belongs to the prototype or constructor
created by that class evaluation. Its key, callable, accessor halves and property
attributes live on that object's shape. Evaluating a class expression again
creates an independent surface; deleting a configurable symbol property removes
it from reflection and calls alike.

Immutable class declarations supply method bodies and compile-time symbol keys
for prototype birth. Runtime keys are retained by their evaluation's existing
traced computed-member slots until that prototype is materialized. Static symbol
members are installed directly on the actual constructor. Property reads and
calls use those objects rather than dispatch data indexed by a declaration id.

## Value representation: NaN-boxing

The generic JavaScript value ABI is a 64-bit NaN-boxed word. Proven native values and specialized storage can use other representations; boxing is required when crossing a generic value boundary.

The encoding piggy-backs on IEEE 754: any `f64` whose exponent is all-ones and whose mantissa is non-zero is a NaN, and there are ~2⁵² distinct NaN bit patterns. Perry uses the high 16 bits as a type tag and the low 48 (or 32) bits as the payload.

| Tag (high 16 bits) | Type | Payload |
|---|---|---|
| `0x7FFC…0001` | `undefined` | — (singleton) |
| `0x7FFC…0002` | `null` | — (singleton) |
| `0x7FFC…0003` | `false` | — (singleton) |
| `0x7FFC…0004` | `true` | — (singleton) |
| `0x7FF9` | Short string (0–5 bytes) | length in bits 40–47, the bytes in bits 0–39 — no allocation |
| `0x7FFA` | BigInt | low 48 bits = heap pointer |
| `0x7FFB` | JS handle | low 48 bits = handle id (V8-backed objects) |
| `0xFFF9` | Native handle | low 48 bits = registry id, not a heap pointer |
| `0x7FFD` | Object / Array / Closure | low 48 bits = heap pointer |
| `0x7FFE` | Runtime-internal word | never a JS value: I32 slot words, route markers, class-id and state captures |
| `0x7FFF` | String | low 48 bits = heap pointer |
| anything else | `f64` | the full 64 bits are the number |

<!-- gc-fact: HANDLE_TAG = 0xFFF9_0000_0000_0000 in crates/perry-abi/src/lib.rs -->
<!-- gc-fact: POINTER_TAG = 0x7FFD_0000_0000_0000 in crates/perry-runtime/src/value/tags.rs -->
<!-- gc-fact: STRING_TAG = 0x7FFF_0000_0000_0000 in crates/perry-runtime/src/value/tags.rs -->
<!-- gc-fact: INTERNAL_WORD_TAG = 0x7FFE_0000_0000_0000 in crates/perry-runtime/src/value/tags.rs -->
<!-- gc-fact: BIGINT_TAG = 0x7FFA_0000_0000_0000 in crates/perry-runtime/src/value/tags.rs -->
<!-- gc-fact: SHORT_STRING_TAG = 0x7FF9_0000_0000_0000 in crates/perry-runtime/src/value/tags.rs -->
<!-- gc-fact: TAG_UNDEFINED = 0x7FFC_0000_0000_0001 in crates/perry-runtime/src/value/tags.rs -->

Source: `crates/perry-runtime/src/value/tags.rs` (the singleton and pointer tags),
with the rest of the `value/` module tree for the encode/decode helpers.
`TAG_HOLE` and `TAG_TDZ` are two further `0x7FFC` singletons the runtime uses
internally; they are not user-observable values.

Three consequences worth noting:

1. **Numbers are free.** A plain `f64` value is its own representation — no boxing, no header, no allocation. Numeric hot loops cost nothing in memory traffic.
2. **The GC can identify pointer values from the tag alone.** When tracing a value, the collector masks the high bits, checks for `0x7FFA`/`0x7FFD`/`0x7FFF`, and either follows the low-48-bit pointer or skips. One form needs one more bit, the growing string below. There is no per-value runtime type lookup.
3. **Type checks are bitwise.** `typeof` and many fast paths in the runtime are register-level mask-and-compare operations.

## Growing strings

A string value has three forms: inline (`0x7FF9`, up to 5 bytes in the word),
heap (`0x7FFF`, a pointer to a header with its bytes behind it) and growing
(`0x7FF9` with bit 47 set). The payload of a growing string is the address of a
32-byte cell divided by 8, because a heap address may itself use bit 47. The
cell holds two lengths, a start and a pointer to a buffer, which is an ordinary
heap string. `value/string_word.rs` answers which form a word has, and
`string/growing.rs` owns the cell.

- A cell never changes the text it shows. An append writes behind the last byte
  that any cell shows and returns a new cell, so a second append to the same
  value copies.
- A reader can borrow a header until the next append. A caller that needs
  a stable header closes the buffer or copies the visible range. The copy
  uses the non-collecting arena path, falling back to a tracked allocation
  when the arena declines. This keeps earlier native arguments valid while
  the runtime prepares the rest of the call. The original append has already
  checked the string length.
- Object keys, `Map` and `Set` keys, and strings that leave the thread or
  enter native code are flat.
- Emitted code never reads a cell. It sends the word to the runtime call it
  already has for the other string forms.

`+` makes this form when the left side has at least 256 bytes and is itself the
result of three such appends, so a text built in a few steps stays flat. The
buffer has room for an eighth more than the text (up to a quarter below 1 KiB).
That room goes back to the heap with the buffer, when the last value that shows
it is dropped. A reader that keeps no header (`js_string_lend_pointer`) leaves
the buffer open; one that closes it before the next append makes the string
wait for thirty appends.

A program that links a native library, or can load a Perry plugin, never makes
the form (`js_growing_strings_off`): such code may decode a value with a
`perry-ffi` that does not know it.

`PERRY_GROWING_STRINGS=1`, set while compiling and while running, makes `+` and
slices use the form wherever it can express the result, so a whole test suite
can run over it.

## Property atoms during realm bootstrap

A program property key has one atom per text. Literal property probes compare
these atoms by identity, so runtime bootstrap must not create a second program
atom before the executable registers its literal images. Builtin global names
have shared static image atoms; constructor statics use ordinary keys in the
constructor's complete attributed property bag.

A provider can initialize the realm before source literals register. For example,
the streams provider installs `ReadableStream.from` during startup. Error's
`isError`, `captureStackTrace`, `prepareStackTrace` and `stackTraceLimit` are
installed together through `ConstructorStatics`, so that early bootstrap keeps
the same statics and inherited identities as later bootstrap. Debug builds assert
that registration cannot encounter another program atom for the same text.
`scripts/check/check_error_statics.py` compares the Error-family statics with Node across
stream and fetch global references.

## Heap layout: one page heap per thread

Ordinary values cross agents through `SerializedValue`. SharedArrayBuffer backing is explicitly shared, and supported transfer operations move ownership. Each collector traces its own heap; shared backing and transfer coordination have separate lifetime rules.

`SerializedValue::Key` carries a `KeyObject` or `CryptoKey` as an opaque
`KeyCopy`. The receiver builds its own key. The message exposes neither the
key material nor its contents in debug output.

Detaching an ArrayBuffer (`buffer::detach_array_buffer`) stays inside `perry-runtime`. Code outside it transfers a view's buffer through `buffer::transfer_view(view, TransferAs::Same | TransferAs::Uint8Array)`. It validates the value, moves the bytes to a fresh ArrayBuffer of the same byteLength (resizable with the same `maxByteLength` when the source is), detaches the source, and returns a view at the same byteOffset and length. It refuses, changing nothing, a detached or zero-length view, a SharedArrayBuffer, and a buffer marked untransferable (the Buffer pool), the buffer of a `WebAssembly.Memory`, a NativeArena, or a buffer carrying a detach key; each refusal is a `TransferRefusal` the caller maps to its own error. Native bytes keep their address and stay accounted as they were, so a transfer costs the same at every size; inline bytes (4096 or fewer), addon-owned bytes and pinned bytes cannot leave their cell and are copied. `buffer::view_prefix` and `buffer::view_extent` read and re-slice the result without transferring. The WHATWG byte streams in `perry-stdlib` (`enqueue`, BYOB `read(view)`, `respond`, `respondWithNewView`) are its callers.

Heap cells live on 4 KiB pages with one size class per page, or on a run of
whole pages when large. Objects are never moved: see
[the heap](garbage-collector.md#heap).

Every allocation is prefixed by an 8-byte `GcHeader`
(`crates/perry-runtime/src/gc/types.rs`):

```rust
#[repr(C)]
pub struct GcHeader {
    pub obj_type: u8,    // GC_TYPE_ARRAY, GC_TYPE_STRING, …
    pub gc_flags: u8,    // MARKED | ARENA | PINNED | TENURED | …
    pub _reserved: u16, // kind-specific facts, including object callability
    pub size: u32,       // total allocation size
}
```

Callers receive a pointer **after** the header (`ptr + 8`), so from TypeScript
code's perspective the header is invisible. The collector finds the header by
subtracting 8.

Allocation uses runtime helpers and inline bump allocation emitted by the
compiler. `gc_malloc` is one allocation entry point, not a call emitted for every
object.

## How the GC finds roots

On native targets the collector reads the thread's stack and callee-saved
registers, and compiled code keeps no record of its live values. wasm and some
other targets publish references in shadow frames. Runtime-owned references
(module globals, pending work, caches, side tables) come from registered root
scanners and handles. See [what keeps an object alive](garbage-collector.md#roots).

## Generations and barriers

Most JS allocations die young. A young collection frees unreached young cells
without looking through old ones; a store of a young reference into an old
object is recorded by a write barrier. See
[generations and collections](garbage-collector.md#collections) and
[barriers](garbage-collector.md#barriers-and-weak-references).

## Why this design

NaN-boxing lets the collector recognise a reference from the value itself. A
non-moving heap lets compiled code and runtime code keep an address across a
collection, so native targets need no root records: the stack is read as it is.

## Profiling Perry's memory on macOS

Two things to know before reading `vmmap`, Instruments' VM Tracker, or
`footprint` output for a Perry binary:

- **The heap does not show up under `MALLOC_*`.** The page heap maps its own
  memory. On Apple platforms it appears as **`Memory Tag 241`**.
- **Other runtime allocations go through mimalloc** (`#[global_allocator]`).
  mimalloc tags its mappings with VM tag 100, which macOS tooling decodes as
  `IOAccelerator`, that is, GPU driver memory. The runtime retags them to
  `VM_MEMORY_APPLICATION_SPECIFIC_1` (240), shown as **`Memory Tag 240`**. Set
  `MIMALLOC_OS_TAG=<n>` to choose the tag; the runtime keeps an explicit
  setting.

  The retag runs from a `__DATA,__mod_init_func` constructor
  (`perry-runtime/src/mimalloc_os_tag.rs`), before `main`, because mimalloc
  reserves its arena on the first allocation during `std`'s startup. Large
  `IOAccelerator` regions are a bug: most likely the module initializer was
  dropped from the link. `crates/perry-runtime/src/gc/tests/os_tag.rs` checks the
  kernel's `user_tag` for a live heap address.

Also note that mimalloc purges freed memory with `MADV_FREE`-style advice:
macOS keeps such pages counted in RSS and `phys_footprint` until memory
pressure, so headline RSS numbers overstate what the process would actually
hold onto under pressure.

- **`__DATA` dirty is not the inline caches any more.** Every property-access
  site used to own a 96-byte `[12 x i64]` cache global — 25 MB of `__bss` on
  a Claude Code build, 18.7 MB of it dirty at idle because a page is dirtied
  by the first cache touched on it (#9708). A site now owns an 8-byte pointer
  **slot** (`@perry_ic_N = private global ptr null`); the cache words are
  allocated from a runtime arena on the site's first *priming* miss and
  published into the slot, so an unexecuted site costs its zero-filled slot
  and nothing resident. The arena is one row of `PERRY_GC_CENSUS`'s
  `side_tables` (`ic.lazy_caches`: resolved sites, arena bytes); a program
  that reports `0` there executed no property site that could prime.

## Source map

Paths, not line numbers. Each row is checked by
`scripts/check/check_gc_doc_claims.py`.

| Topic | File | Symbol to look for |
|---|---|---|
| NaN-boxing tags | `crates/perry-runtime/src/value/tags.rs`, `crates/perry-abi/src/lib.rs` | `POINTER_TAG`, `STRING_TAG`, `HANDLE_TAG` |
| Is it a string, its form, its bytes, its length | `crates/perry-runtime/src/value/string_word.rs` | `is_string_bits`, `str_bytes_from_jsvalue` |
| `GcHeader`, type and flag constants | `crates/perry-runtime/src/gc/types.rs` | `GcHeader` |
| Page heap | `crates/perry-runtime/src/pheap/alloc.rs` | `alloc_small` |
| Stack scan | `crates/perry-runtime/src/pheap/scan.rs` | `for_each_word` |
| Remembered list | `crates/perry-runtime/src/pheap/remset.rs` | `remember` |
| `gc_malloc` | `crates/perry-runtime/src/gc/malloc.rs` | `gc_malloc` |
| Shadow frames | `crates/perry-runtime/src/gc/roots/shadow_stack.rs` | `js_shadow_frame_push` |
| Registered root scanners | `crates/perry-runtime/src/gc/roots.rs` | `gc_register_mutable_root_scanner` |
| Write barriers | `crates/perry-runtime/src/gc/barrier_store.rs` | `runtime_write_barrier_slot` |
| Collection triggers | `crates/perry-runtime/src/gc/policy.rs` | `gc_check_trigger` |

<!-- gc-symbol: GcHeader in crates/perry-runtime/src/gc/types.rs -->
<!-- gc-symbol: alloc_small in crates/perry-runtime/src/pheap/alloc.rs -->
<!-- gc-symbol: for_each_word in crates/perry-runtime/src/pheap/scan.rs -->
<!-- gc-symbol: remember in crates/perry-runtime/src/pheap/remset.rs -->
<!-- gc-symbol: gc_malloc in crates/perry-runtime/src/gc/malloc.rs -->
<!-- gc-symbol: js_shadow_frame_push in crates/perry-runtime/src/gc/roots/shadow_stack.rs -->
<!-- gc-symbol: gc_register_mutable_root_scanner in crates/perry-runtime/src/gc/roots.rs -->
<!-- gc-symbol: runtime_write_barrier_slot in crates/perry-runtime/src/gc/barrier_store.rs -->
<!-- gc-symbol: gc_check_trigger in crates/perry-runtime/src/gc/policy.rs -->
