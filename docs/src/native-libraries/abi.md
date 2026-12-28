# Functions for Bindings (`perry-ffi`)

`perry-ffi` is the Rust crate that a [native binding](authoring-guide.md) uses to read arguments,
create JavaScript values and settle promises. Its types stay the same when Perry's runtime changes
inside, so use nothing else of Perry.

```toml
[dependencies]
perry-ffi = { git = "https://github.com/PerryTS/perry", rev = "<a tested commit>" }
```

It is not on crates.io. The feature `runtime-link` is for the tests of your crate only: Perry links
the runtime when it builds the program.

## What it has

The [source](https://github.com/PerryTS/perry/blob/main/crates/perry-ffi/src/lib.rs) has the exact
signatures and the rules of each function.

| For | Use |
|---|---|
| Strings and bytes | `alloc_string`, `read_string`, `read_bytes`, `copy_string_from_raw` |
| Any JavaScript value | `JsValue`, `string_arg_ptr`, `optional_number` |
| Arrays | `js_array_alloc`, `js_array_push`, `js_array_get`, `js_array_set`, `js_array_length` |
| Objects | `alloc_object`, `alloc_null_proto_object`, `object_field_by_name`, `build_object_shape` with `js_object_alloc_with_shape` |
| `Buffer`, `Uint8Array`, `BigInt` | `alloc_buffer`, `read_buffer_bytes`, the module `bytes`, `alloc_bigint_from_str`, `read_bigint_limbs` |
| Functions | `JsClosure` with `call0` to `call4`, `alloc_closure` |
| Promises | `JsPromise` |
| Work on other threads | `pool::submit`, `spawn_blocking` |
| Sockets | `turnloop_net` |
| Objects that stay in Rust | `register_handle`, `get_handle`, `with_handle`, `take_handle`, `drop_handle` |
| Values that you keep | `gc_register_mutable_root_scanner`, `TransientRootScope` |
| Errors and warnings | `throw_with_code`, `error_value_with_code`, `emit_warning` |
| JSON | `json_stringify` |
| Wake the program from another thread | `notify_main_thread` |

## Rules

**The garbage collector moves values.** A borrowed string or buffer is valid only until the next
call that creates a value. Copy what you need first:

```rust
use perry_ffi::{alloc_string, read_string, JsString, StringHeader};

/// # Safety
/// `name` must be null or a Perry string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_greet(name: *mut StringHeader) -> *mut StringHeader {
    let name = read_string(unsafe { JsString::from_raw(name) }).unwrap_or("world");
    let greeting = format!("Hello, {name}!");   // a copy in Rust
    alloc_string(&greeting).as_raw()
}
```

- If you hold a value while you create another, keep it in a `TransientRootScope`.
- If you hold a value after your function has returned, show it to the collector with a
  [scanner](authoring-guide.md#a-callback-that-you-keep).

**JavaScript values belong to the thread of the program.** Another thread carries plain Rust data.
Build the result with `JsPromise::resolve_with`, which runs on the right thread.

**A rejection should be an `Error`.** `JsPromise::reject_string` makes one. `reject_with` builds an
error with more fields, and `reject` takes any value.

**Do not build values from bits.** The tags inside a `JsValue` are not part of the promise that
`perry-ffi` makes; use its constructors.

## Versions

The manifest says which version of these types a package was built for, see
[`abiVersion`](manifest-v1.md#abiversion).
