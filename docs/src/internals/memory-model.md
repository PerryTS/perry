# Memory model

How a compiled program represents JavaScript values and where they live. Read this before you change
a value tag, an object header, a string form, or anything that moves a value between threads. How
unused memory is found and freed is in [Garbage collector](garbage-collector.md).

## Values are NaN-boxed

A JavaScript value is one 64-bit word. A number is its own `f64`. Everything else is a NaN whose
high 16 bits name the type and whose low bits hold the payload:

| High 16 bits | Type | Payload |
|---|---|---|
| `0x7FFC` | `undefined` (1), `null` (2), `false` (3), `true` (4) | the number in the low bits |
| `0x7FF9` | Short string, up to 5 bytes | length in bits 40–47, the bytes in bits 0–39 |
| `0x7FF9`, bit 47 set | [Growing string](#growing-strings) | cell address divided by 8 |
| `0x7FFA` | BigInt | heap pointer (low 48 bits) |
| `0x7FFB` | JS handle | handle id, for objects of an embedded V8 |
| `0xFFF9` | Native handle | registry id, not a pointer |
| `0x7FFD` | Object, array, function | heap pointer |
| `0x7FFE` | Internal word of the runtime | never a JavaScript value |
| `0x7FFF` | String on the heap | heap pointer |
| anything else | Number | the `f64` itself |

<!-- gc-fact: HANDLE_TAG = 0xFFF9_0000_0000_0000 in crates/perry-abi/src/lib.rs -->
<!-- gc-fact: POINTER_TAG = 0x7FFD_0000_0000_0000 in crates/perry-runtime/src/value/tags.rs -->
<!-- gc-fact: STRING_TAG = 0x7FFF_0000_0000_0000 in crates/perry-runtime/src/value/tags.rs -->
<!-- gc-fact: INTERNAL_WORD_TAG = 0x7FFE_0000_0000_0000 in crates/perry-runtime/src/value/tags.rs -->
<!-- gc-fact: BIGINT_TAG = 0x7FFA_0000_0000_0000 in crates/perry-runtime/src/value/tags.rs -->
<!-- gc-fact: SHORT_STRING_TAG = 0x7FF9_0000_0000_0000 in crates/perry-runtime/src/value/tags.rs -->
<!-- gc-fact: TAG_UNDEFINED = 0x7FFC_0000_0000_0001 in crates/perry-runtime/src/value/tags.rs -->

`crates/perry-runtime/src/value/tags.rs` defines the tags. `TAG_HOLE` and `TAG_TDZ` are two more
`0x7FFC` words that a program never sees.

So numbers need no allocation, the collector knows a pointer from its tag alone, and `typeof` is a
mask and a compare. Proven code can hold a value in another form; see [Whole-program
representation](representation.md).

## Objects on the heap

Each thread has its own heap: a nursery (Eden and two survivor spaces), an old generation, storage
for large objects, and cells from malloc. An allocation starts with 8 bytes that the program never
sees (`crates/perry-runtime/src/gc/types.rs`):

```rust
#[repr(C)]
pub struct GcHeader {
    pub obj_type: u8,    // GC_TYPE_ARRAY, GC_TYPE_STRING, …
    pub gc_flags: u8,    // MARKED | ARENA | PINNED | TENURED | HAS_SURVIVED | …
    pub _reserved: u16,  // facts of the type, such as whether an object can be called
    pub size: u32,       // whole size, to walk a block
}
```

Everybody else holds the address after it, and the collector subtracts 8. Emitted code allocates by
moving a cursor and writes the complete layout itself; the other paths are helpers of the runtime.

## Growing strings

`text += part` in a loop would copy the text each time. A growing string avoids that. Its word
points to a 32-byte cell with two lengths, a start and a buffer; the buffer is an ordinary heap
string. `value/string_word.rs` says which form a word has, and `string/growing.rs` owns the cell.

- **A cell never changes the text it shows.** An append writes behind the last byte that any cell
  shows and returns a new cell. A second append to the same value copies.
- A reader can borrow a header until the next append. A caller that needs it longer closes the
  buffer or copies the part that is visible.
- Property keys, keys of `Map` and `Set`, and strings that go to another thread or to native code
  are flat.
- Emitted code never reads a cell. It passes the word to the call it already has for strings.

`+` makes this form when the left side has at least 256 bytes and comes from three such appends. The
buffer has an eighth more room than the text (up to a quarter below 1 KiB). A reader that closes a
buffer before the next append makes the string wait for thirty more.

A program that takes a text apart from the front (`s = s.slice(n)`, also with `substring` or
`substr`) gets the form as well. The first 63 rests in a row are copies; the next one is a cell that
starts inside the buffer of the string before it. `trimStart` on a flat string copies and counts. A
rest under 4 KiB is a copy, and so is one shorter than half of the buffer. So a string keeps at most
about twice its own bytes alive, and all copies of a text together stay below a small multiple of it.

A cell of this kind ends where its buffer ends, so `indexOf`, `startsWith`, `charAt` and the like
read it in place. Emitted code reads a character of a flat string without a call, but not one of a
cell. A cell that is read by index more often than once for each 64 bytes therefore gives a flat rest,
which starts to count again. The count of these reads stops at 65,535, so a cell of 4 MiB or more stays
one however often it is read by index. A reader that needs a header, such as a regular expression, copies the
rest.

A program that links a native library or can load a plugin never uses the form
(`js_growing_strings_off`), because a library built with an older `perry-ffi` does not know it.

To test it everywhere, set `PERRY_GROWING_STRINGS=1` while compiling and while running. `+` and
slices then use it wherever they can.

## One atom for each property name

Property lookups compare names by identity, so a name must have one atom in the whole program.
Built-in names have static ones. Code that runs before the program has registered its literals, such
as a provider that creates the realm early, must not make a second atom for the same text. Debug
builds assert this.

## Classes that are evaluated more than once

A class expression can run many times, and each run creates its own class. A computed member belongs
to the prototype or constructor of that run: its key, function, accessors and attributes are on that
object's shape. Reads and calls use the object, never a table by declaration. Deleting such a member
removes it from reflection and from calls alike.

## Between threads

A value of one thread is invalid on another.

- Ordinary values cross as a `SerializedValue`, a copy. A `KeyObject` or `CryptoKey` crosses as an
  opaque `KeyCopy`; debug output shows nothing of the key.
- The memory of a `SharedArrayBuffer` is shared.
- An `ArrayBuffer` can be transferred: ownership moves, and the source is detached.

Outside `perry-runtime`, transfer the buffer of a view with `buffer::transfer_view`. It moves the
bytes, detaches the source, and returns a view with the same offset and length. Native bytes keep
their address, so this costs the same at every size; it copies up to 4096 bytes stored inline, bytes
that an addon owns, and pinned bytes. It refuses, and changes nothing, for a detached or empty view,
a `SharedArrayBuffer`, the buffer of a `WebAssembly.Memory` or a native arena, and a buffer that is
marked as not transferable or has a detach key. Each refusal is a `TransferRefusal`, which the
caller turns into its own error.

## Reading a memory profile on macOS

- **The heap is not under `MALLOC_*`.** The runtime allocates with mimalloc, and its regions show as
  `Memory Tag 240`. `MIMALLOC_OS_TAG=<n>` changes the number.
- **A large `IOAccelerator` region is a fault**, not GPU memory. That is mimalloc's own tag, and it
  means that `mimalloc_os_tag.rs` did not run. It must run before `main`: mimalloc reserves its
  first arena during startup, and later allocations stay in it.
- **Resident memory stays high** after a collection. macOS counts freed pages until something else
  needs them.
- **An inline cache costs 8 bytes until it is used.** Each property access has an empty pointer. The
  cache itself is allocated at the first miss that can fill it. `PERRY_GC_CENSUS` lists them as
  `ic.lazy_caches`.

## Where things are

| Subject | File | Look for |
|---|---|---|
| Value tags | `crates/perry-runtime/src/value/tags.rs`, `crates/perry-abi/src/lib.rs` | `POINTER_TAG`, `STRING_TAG`, `HANDLE_TAG` |
| Forms of a string | `crates/perry-runtime/src/value/string_word.rs` | `is_string_bits`, `str_bytes_from_jsvalue` |
| Header, types and flags | `crates/perry-runtime/src/gc/types.rs` | `GcHeader` |
| Allocation outside the arena | `crates/perry-runtime/src/gc/malloc.rs` | `gc_malloc` |
| Shadow frames | `crates/perry-runtime/src/gc/roots/shadow_stack.rs` | `js_shadow_frame_push` |
| Root scanners | `crates/perry-runtime/src/gc/roots.rs` | `gc_register_mutable_root_scanner` |
| Copying minor | `crates/perry-runtime/src/gc/copying.rs` | `move_young` |
| Promotion in place | `crates/perry-runtime/src/arena/promote.rs` | `finish_in_place_promotion` |
| Age of promotion | `crates/perry-runtime/src/gc/tenuring.rs` | `tenuring_survivals` |
| Write barriers | `crates/perry-runtime/src/gc/barrier_store.rs` | `runtime_write_barrier_slot` |
| Pinning | `crates/perry-runtime/src/gc/pin.rs` | `pin_object` |
| Conservative pins | `crates/perry-runtime/src/gc/rewrite.rs` | `is_conservatively_pinned` |
| Triggers | `crates/perry-runtime/src/gc/policy.rs` | `gc_check_trigger` |

<!-- gc-symbol: GcHeader in crates/perry-runtime/src/gc/types.rs -->
<!-- gc-symbol: gc_malloc in crates/perry-runtime/src/gc/malloc.rs -->
<!-- gc-symbol: js_shadow_frame_push in crates/perry-runtime/src/gc/roots/shadow_stack.rs -->
<!-- gc-symbol: gc_register_mutable_root_scanner in crates/perry-runtime/src/gc/roots.rs -->
<!-- gc-symbol: move_young in crates/perry-runtime/src/gc/copying.rs -->
<!-- gc-symbol: finish_in_place_promotion in crates/perry-runtime/src/arena/promote.rs -->
<!-- gc-symbol: tenuring_survivals in crates/perry-runtime/src/gc/tenuring.rs -->
<!-- gc-symbol: runtime_write_barrier_slot in crates/perry-runtime/src/gc/barrier_store.rs -->
<!-- gc-symbol: pin_object in crates/perry-runtime/src/gc/pin.rs -->
<!-- gc-symbol: is_conservatively_pinned in crates/perry-runtime/src/gc/rewrite.rs -->
<!-- gc-symbol: gc_check_trigger in crates/perry-runtime/src/gc/policy.rs -->

`scripts/check/check_gc_doc_claims.py` compares this table and the tags above with the code.
