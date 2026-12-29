# Native Payloads

How to write a JavaScript object that owns native state, such as a hash, a database or a socket: an
ordinary object with one traced cell that holds the Rust value. Read this before you add such an
object to the runtime, the standard library or a binding crate.

The API and its rules are in `crates/perry-runtime/src/native_payload.rs`, the cell in
`native_handle.rs`, the class ids in `native_class_ids.rs`. The smallest complete example is `Hash`
in `crates/perry-stdlib/src/crypto/hash_handles.rs`.

The object can also need native code that calls JavaScript, a stream or a socket. That is [Native
payloads with callbacks, streams and sockets](native-payload-families.md).

## The shape

A family's JS value is an ordinary `GC_TYPE_OBJECT`:

| Part | Where | Gives |
|---|---|---|
| family class id | `ObjectHeader.class_id`, from `native_class_ids.rs` | `instanceof`, receiver checks, the worker-transfer guard |
| prototype | one per family per realm, built on first use, rooted by the runtime | methods, `constructor`, `typeof` / `Object.keys` / `JSON` / identity of a plain object |
| own properties | ordinary fields set at allocation | node's enumerable own properties (`_options`, `_decoder`, ...) |
| payload | `ObjectMeta.native_state` = POINTER_TAG-boxed `GC_TYPE_NATIVE_HANDLE` cell owning a `Box<T>` | the native state, traced as a child edge of the meta record |
| JS state | hidden own key `#<perry:native-payload-js-state>` holding an ordinary object | every JS value the family keeps (listeners, pipe targets, options) |

There is no id, no registry, no address-keyed table and no root scanner. The object is the only
owner of its payload, and the collector sees that edge.

## Lifetime

* `native_payload::alloc(&FAMILY, payload, external_bytes, own_props)` creates the object and its
  cell and reports `external_bytes` to GC pacing (`gc_note_external_side_alloc`).
* `native_payload::alloc_closed(&FAMILY, own_props)` creates the same object and cell in CLOSED
  state. `lifecycle` distinguishes Open, Closing and Closed.
* `native_payload::payload_mut::<T>(this, &FAMILY)` is the receiver check and the payload borrow in
  one: `Ok(&mut T)`, `Err(Closed)` or `Err(Foreign)`.
* `native_payload::close(this, &FAMILY)` is explicit close: it drops the `Box<T>` now (or after the
  outermost active C call) and releases the bytes. The object stays valid and later reads as
  `Closed`. Release keeps `finalized = 0` and the owner edge traced. Only sweep and worker teardown
  finalize the cell. `attach` reopens the same cell; object identity, properties, prototype and
  links stay intact.
* If nothing closes it, the sweep that finds the object (and so the cell) dead drops the payload; a
  worker's teardown drops what is left. The drop runs exactly once on every path.
* `native_payload::set_external_bytes` re-states the retained bytes after a buffer grows or is
  released.

## Rules for a payload type `T`

1. Plain Rust data only: no JS values, no NaN-boxed bits, no GC pointers. Anything JS goes on the
   object (own property, or `native_payload::js_state`).
2. One payload type per family.
3. `Drop for T` allocates nothing on the GC heap, calls no JS and touches no thread-locals (it runs
   inside a collection or during thread teardown).
4. `external_bytes` counts memory the payload really retains (heap buffers it owns), re-stated when
   that changes. Do not count transient work buffers or bytes that were already handed to JS. A
   payload's working buffers come from `PayloadBuffer` (below), whose owner counts them exactly; add
   `owner.bytes()` into the stated bytes.
5. Do not hold the `&mut T` from `payload_mut` across `close` or `attach` of the same object or
   across a call that can re-enter the family on the same object. If the method allocates or calls
   JS while holding it, root the receiver first (`RuntimeHandleScope::root_nanbox_f64`) and return
   `this` from the root.
6. Decode and validate arguments before borrowing when you can.

## Working buffers (`PayloadBuffer`)

Code: `perry-runtime/src/native_payload_buffer.rs`; binding crates use perry-ffi
`native_payload::buffer`. A codec's large working memory (a window, hash tables, an output scratch)
is raw bytes owned by the payload: never traced, never a JS value or a GC pointer.

* `PayloadBuffer::alloc(owner, len) -> (ptr, len)`, `grow`, `shrink`, `release`. Blocks are zeroed
  and 16-byte aligned. The `PayloadBufferOwner` lives in `T` and counts the exact bytes of its live
  buffers; the family adds `owner.bytes()` into every external-bytes statement (`alloc`,
  `set_external_bytes`, `StepOut::external_bytes`). perry-ffi's `BufferOwner` keeps the owner behind
  an `Rc`, and its `PayloadBuffer` frees itself on drop.
* `Drop for T` frees the buffers. `close` (a stream's `destroy()`) drops `T` at once, so the bytes
  return before any collection; the sweep or worker teardown is the backstop for a payload nobody
  closed.
* A C codec with a custom allocator hook gets the owner as `alloc(opaque, size)` /
  `free(opaque, ptr)` (`BufferOwner::hook()`, brotli's `CAllocator` shape; the size rides in a
  16-byte prefix). Keep an owner clone in the codec state so `opaque` outlives every block.
* Every byte comes from one internal function, `backing`, the global allocator.
* zlib (`perry-ext-zlib`): brotli's state and every brotli allocation (both directions), the inflate
  state with its 32 KiB window, and the output scratch are buffers. The deflate compressor's arrays
  are boxed inside miniz_oxide and zstd allocates in C without a hook here, so those stay on their
  own allocators with their sizes stated as before.

## Private classes with properties of their own

For a private class, call `native_payload::private_prototype` before allocating the first instance.
The family holds the original prototype in the realm's traced prototype slots. Reassigning the
constructor's writable `prototype` property leaves that root intact.

Each `BirthProperty` holds a runtime handle for its getter or data value. `alloc_with_descriptors`
roots the payload cell across instance allocation. `define_birth_properties` reads each handle while
installing the keys in order. After publication the ordinary property slots trace the values. A
fresh getter belongs to its instance. A shared getter needs a traced owner between births. Use
`require_brand` in methods that require the receiver's native payload.

## Not this shape

* Families with no native state (EventEmitter, Headers metadata): plain fields on an ordinary
  object, no payload.
* Families whose node objects are streams with JS-visible state (`Sign`/`Verify` are `Writable`s
  with `_events` / `_writableState`): the stream object model first, then the payload for the native
  part.
* Values with a typed-receiver codegen path that passes the handle as an `i64` (`StringDecoder`):
  retarget the codegen rows in the same PR.

## Families in a binding crate (the C ABI)

A binding crate links only `perry-ffi`, so it cannot instantiate the generic
`native_payload::alloc::<T>`. It declares its family as a `static`
`perry_ffi::native_payload::PayloadFamily::new::<T>(class_id, name, links_owner, vtable).with_installer(install)`
and calls the same operations through `perry_ffi::native_payload`: `alloc`, `alloc_closed`,
`get_mut` (checked by class id, layout and vtable), `close`, `reopen`, `lifecycle`, `owner_link`,
`link_ref`/`link_unref`, `link_event_owner`, `js_state`, `set_external_bytes`, and
`prototype_method` for the installer. They forward to `native_payload_abi.rs`, which runs the
in-tree code: one cell, one lifecycle, one owner link. The descriptor's first word is perry-ffi's
layout digest; the runtime refuses a descriptor with another one. Every rule above holds unchanged.

## Converting a family

For a family `X` that still uses `register_handle` or `register_reclaimable_handle` and arms in the
dispatch hub:

1. Measure node first: `Object.keys(x)`, `JSON.stringify(x)`, `x.constructor.name`,
   `Object.getOwnPropertyNames(Object.getPrototypeOf(x))`, `x instanceof <export>`. Write them into
   the gap test.
2. Take the next id in `native_class_ids.rs`: add the `pub const`, append it to `ALL`, move
   `NATIVE_BACKED_LAST`, extend the transfer-guard test. Keep the prototype-slot assertion in
   `native_payload.rs` green (raise `PROTOTYPE_SLOTS` if needed).
3. Turn the handle struct into the payload `T`: drop `Mutex`es (the payload is single-threaded),
   move every JS value (closure bits, NaN-box words, `Vec<i64>` listeners) out to the JS-state
   object or an own property.
4. Declare `static X_FAMILY: NativePayloadFamily` with `install_prototype` installing each method
   via
   `PayloadPrototype::method(name, fn_info!(thunk, n; with_declared(n), with_flags(FN_BUILTIN)), n)`.
   Each thunk is `extern "C" fn(*const ClosureHeader, JsThis, f64 x n) -> f64`; strip trailing
   `undefined`s if the old code looked at `args.len()`.
5. The creator returns `native_payload::alloc(&X_FAMILY, payload, bytes, &[(b"own", value), ...])`.
6. Explicit close / end / final / digest calls `native_payload::close` (or re-states bytes when node
   keeps the object usable afterwards). Reopen is `lifecycle` → open the C resource → `attach` into
   the same CLOSED cell. `AttachMiss::{Open, Closing, Finalized, Foreign}` reject the install and
   drop its input; never replace a live/busy payload or revive a finalized cell. Reopenable families
   stamp `next_open_serial()` in the payload, every child and resource completion; check
   `OpenSerial` equality before resource use.
7. Add `("module", "Export") => class id` to `native_payload::export_class_id` so `instanceof`
   answers.
8. Delete, in the same PR: the `register_*handle` producer, the dispatch-hub method arm and property
   arm, `retain_strongly` calls, the family's root scanner and thread-exit payload releaser, async
   pump hooks that only served handle ids, `native_table` rows that pass the id, and any
   `registry_lifetime_allowlist.json` entry the deletion makes stale.
9. Run `python3 scripts/check/native_handle_ledger.py --update` (counts may only go down) and
   regenerate `gc_effects` tables if a creator now allocates.
10. Tests: a gap test with node's expected output (shape, identity, `Map` / `WeakMap` keys,
    `instanceof`, errors after close), a churn test (200k create/use/close cycles flat in RSS), and
    run it with `PERRY_GC_SCHEDULE_SEED` (seeded moving GC).
