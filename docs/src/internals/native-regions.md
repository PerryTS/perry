# Native regions

How codegen keeps a value in machine form inside one function, and how that choice is
recorded and checked. Read this before you change `Buffer` and `Uint8Array` access, or
code in `crates/perry-codegen/src/native_value/`. The representation of values across
the whole program is a different subject: see
[Whole-program representation](representation.md).

To see the records for a program, compile it with the checks on:

```sh
perry compile main.ts --verify-native-regions
```

The build fails if a record claims something its proof does not support. The flag also
turns the per-module object cache off, so every module is lowered again.
`PERRY_NATIVE_REPS=1` writes the records to `native-reps.json` without checking them.

## From a value to a record

1. Lowering an expression produces a `LoweredValue`: its JavaScript kind, its
   `NativeRep`, its LLVM type and the SSA value.
2. The `NativeRep` (`rep.rs`) is a contract, not an optimization: `I32`, `U64`, `F32`,
   `BufferLen`, `BufferView`, `JsValue` and so on.
3. `materialize_js_value` is the one place where a native value becomes a JavaScript
   value again. It records a reason and the conversion that was used.
4. The artifact (`artifact.rs`) holds one record for each such value: function, block,
   representation, bounds state, alias state, access mode and conversion. A labeled loop
   gives its records a stable `region_id`, so a test can name the region.

These records do not describe the calling convention of functions. Some representations
never leave the region that made them: `BufferView`, `NativeHandle`, `PromiseBoundary`,
the POD records, and `F32`, which must be widened to a double first.

## Buffer and `Uint8Array` access

A read or write of a tracked buffer goes through one proof:

1. Find the `BufferViewSlot` of the receiver.
2. Compute the `BoundsState` from loop and length facts.
3. If the bounds are unknown, call the runtime helper instead.
4. Otherwise build a `BufferAccessProof` from the bounds, the alias state and the state
   of the cached data pointer, and emit the load or store from it.

`proof.may_emit_inbounds` alone decides whether `getelementptr inbounds` is emitted, and
`proof.may_emit_noalias` alone decides on alias metadata.

| Access mode | Meaning |
|---|---|
| `unchecked_native` | A direct load or store. Needs proven or guarded bounds. |
| `checked_native` | A native access behind a guard. Needs proven or guarded bounds. |
| `dynamic_fallback` | The runtime helper. Must record why. |

`--disable-buffer-fast-path` sends every access to the runtime helper. Use it to find out
whether this path causes a fault.

## What the check refuses

`verify.rs` rejects a record that has:

- `inbounds` without proven or guarded bounds, or `noalias` without a proven or guarded
  alias state;
- a native access with unknown bounds, or through a data pointer that was invalidated;
- an `explicit_assume` used as the proof of bounds;
- an LLVM type that does not match its representation;
- a region-local representation that escaped;
- a conversion without a reason, with another reason than its record, or with the wrong
  signedness;
- a runtime fallback without a reason.
