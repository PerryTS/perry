# Source text of functions

How a compiled program keeps the text that `Function.prototype.toString()` returns. For changes to
the `.perry_src` section or to function records.

A program contains the source of a function only when it may be asked for. The compiler keeps it for
values that reach a call which can read it: `toString` on a function, `String(value)`, a conversion
to a string.

The text has no types. `erased_source.rs` in `perry-hir` overwrites them in the source of the module
with blanks of the same length, as Node's type stripping does, so the program holds one copy and the
spans stay valid. The compiler keeps the original beside it until the module is lowered. Enums and parameter properties have a meaning at run time and remain as written.

## Two forms

**Small functions**, up to 512 bytes (`RETAINED_SOURCE_RAW_MAX_BYTES`), are stored as raw text.

**Larger ones** are ranges in 4 KiB frames, each compressed on its own with raw DEFLATE. A frame has
two little-endian `u32` lengths, compressed and decoded, and then its data; the next frame starts at
`frame + 8 + compressed_len`. Nested functions share the frames of the outer one. A frame can end in
the middle of a character, because the range is assembled from bytes before it becomes a string.

The flags `FN_HAS_SOURCE` and `FN_SOURCE_BLOCKS` in the function record say which form it has. A
framed record holds the distance to the first frame, the offset inside it and the length:

- a function without a versioned clone stores them in the fields that the clone would use, so the
  record stays 64 bytes;
- a function with one has a 16-byte tail for them. The tails for name and constructor come after it.

A read unpacks into scratch memory of that call, follows the next frames as needed, and keeps
nothing. Frames are data of the compiler and are trusted. Nothing changes the original bytes.

Classes, methods and accessors read through reflection, overrides at run time, and images that can
be unloaded register raw text and own it themselves.

## Measuring

- `PERRY_SOURCE_NEED_REPORT=owners.tsv`, set while compiling, lists which functions keep text. It
  also writes `owners.modules.tsv` and `owners.summary.tsv`. `blob_bytes` counts text and
  `physical_bytes` what is in the file; the sum of the second equals the size of `.perry_src`. The
  object cache is not used.
- `PERRY_SOURCE_READ_COUNT=1`, set while running, prints how often a text was read.
  `function_to_string` and `class_source` count requests, `retained_info` those that a function
  record answered, `framed` those that unpacked a frame, and `class_error` those of an error about a
  readonly static member. Counters can overlap. A program that reads none prints nothing.

## With a native host {#native-hosts}

These belong to `perry-runtime` with `native-host-objects` or `native-host-jobs`, for a [native
host](../cli/native-hosts.md) written in Rust.

- A handle for a class method keeps the function it found on the prototype.
  `perry_function_definition_copy_v2` follows the same function, also after somebody replaces the
  property. A function without compiled source returns status 1.
- `perry_host_browser_constructor_install_v1(identify, construct)`, called when the realm is
  created, lets the host build its own objects for `new`. `identify` gets the bits of the function
  and must not allocate or call JavaScript. `construct` gets the target, the arguments, their count
  and the new target. It returns a 32-bit status, 32 zero bits and a value: 0 returns the value, 1
  throws it, 2 continues in the ordinary way. Installing the same pair again is allowed.
- With `native-host-jobs` a host can take a worker identity before the heap exists, and drop pending
  microtasks when it ends.
