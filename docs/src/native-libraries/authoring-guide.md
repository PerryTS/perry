# Write a Native Binding

This page shows how to make a Rust library, or an API of a system, usable from TypeScript.
You need Rust and `perry`.

## Start

```bash
perry native init my-bindings \
  --description "PDF text for Perry" \
  --upstream-dep 'pdfium-render = "0.8"' \
  --github-owner your-name
cd my-bindings
```

This makes a package with one example function:

| File | What it holds |
|---|---|
| `src/lib.rs` | The functions in Rust |
| `src/index.ts` | What other programs import |
| `package.json` | The list of the functions, under `perry.nativeLibrary` |
| `Cargo.toml` | The dependency on `perry-ffi` and on your library |
| `.github/workflows/release.yml` | Builds the library for macOS, Linux and Windows when you push a tag |

A function appears in three places, always under the same name.

### Rust

```rust
use perry_ffi::{alloc_string, StringHeader};

/// # Safety
/// `buf` must be null or valid for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_pdf_parse(buf: *const u8, len: usize) -> *mut StringHeader {
    let bytes = if buf.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(buf, len) } };
    match extract_text(bytes) {
        Ok(text) => alloc_string(&text).as_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}
```

Use only [`perry_ffi`](abi.md), never `perry_runtime`: its types change without notice.

### `package.json`

```json
{
  "name": "my-bindings",
  "version": "0.1.0",
  "main": "src/index.ts",
  "types": "src/index.ts",
  "perry": {
    "nativeLibrary": {
      "abiVersion": "0.5",
      "functions": [
        { "name": "js_pdf_parse", "params": ["buffer+len"], "returns": "string" }
      ],
      "targets": {
        "macos":   { "crate": ".", "lib": "libperry_ext_my_bindings.a" },
        "linux":   { "crate": ".", "lib": "libperry_ext_my_bindings.a" },
        "windows": { "crate": ".", "lib": "perry_ext_my_bindings.lib" }
      }
    }
  }
}
```

`params` and `returns` say how each value is passed. [The manifest](manifest-v1.md) lists all
types. A wrong type is not noticed: the function then gets wrong values.

### TypeScript

```typescript
{{#include ../../examples/_fixtures/native-libraries/my-bindings/src/index.ts}}
```

The wrapper must call the `js_…` function by its name.

If `index.ts` only declares a function `js_<package>_<name>`, programs can also import it under
its short name: `js_webgpu_request_adapter` of `@perryts/webgpu` as `requestAdapter`. A function
that you write yourself under that name comes first.

## Check

```bash
perry native validate
```

This builds the library and compares its functions with `package.json`. It fails if a declared
function does not exist, and names each `js_…` function that is not declared. It needs `nm`, so
it does not run on Windows without one.

## Try it in a program

In another directory:

```bash
perry init test-app && cd test-app
npm install ../my-bindings
```

Add `"my-bindings"` to `perry.allow.nativeLibrary` in the `package.json` of the program, and import
it:

```typescript
{{#include ../../examples/_fixtures/native-libraries/my-bindings/test-app.ts}}
```

## Publish

A package can ship its source, ready-made libraries, or both:

| | What the user needs |
|---|---|
| Source: `crate` and `lib` in the manifest | Rust; the first build is slow |
| Ready-made: `prebuilt` in the manifest | nothing; the package is larger |

```json
"targets": {
  "macos":   { "prebuilt": "./prebuilt/macos/libperry_ext_my_bindings.a" },
  "windows": { "prebuilt": "./prebuilt/windows/perry_ext_my_bindings.lib" }
}
```

Push a tag such as `v0.1.0` to build the libraries on GitHub. The workflow attaches them to the
release; copy them into the package yourself, and add their directory to `files` in `package.json`.
If `prebuilt` names a file that is missing, the build of the user stops.

Pin `perry-ffi` in `Cargo.toml` to a tag or commit of Perry that you tested, not to `main`.

## Common cases

### Work that takes long

Do it on another thread and return a `Promise`. Declare `"returns": "promise"`.

```rust
use perry_ffi::{pool, read_string, JsPromise, JsString, Promise, StringHeader};

/// # Safety
/// `input` must be null or a Perry string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_my_digest(input: *mut StringHeader) -> *mut Promise {
    let promise = JsPromise::new();
    let raw = promise.as_raw();
    // Copy the argument: the other thread must not touch JavaScript values.
    let input = read_string(unsafe { JsString::from_raw(input) }).unwrap_or_default().to_owned();

    let _ = pool::submit(
        move || digest(&input),            // on a worker thread
        move |outcome| match outcome {     // on the thread of the program
            pool::Outcome::Done(Ok(hex)) => promise.resolve_string(&hex),
            pool::Outcome::Done(Err(e)) => promise.reject_string(&e),
            pool::Outcome::Cancelled => promise.reject_string("cancelled"),
            pool::Outcome::Failed => promise.reject_string("digest panicked"),
        },
    );
    raw
}
```

Use `spawn_blocking` for work that waits for a long time, and `turnloop_net` for sockets. There is
no Tokio runtime in Perry, so a library that needs one must bring and start its own.

### An object that stays in Rust

Give the program a handle to it:

```rust
use perry_ffi::{get_handle, register_handle, Handle};

pub struct Counter { value: u64 }

#[unsafe(no_mangle)]
pub extern "C" fn js_counter_new() -> Handle {
    register_handle(Counter { value: 0 })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_counter_get(handle: Handle) -> f64 {
    get_handle::<Counter>(handle).map(|c| c.value as f64).unwrap_or(0.0)
}
```

Declare the type as `{ "kind": "handle", "type": "Counter" }`. JavaScript sees an object without
fields. [Handles](manifest-v1.md#handles) can also name a function that frees them.

### A callback that you keep

The garbage collector does not see a function that only your Rust code holds: it would free or move
it, and the next call would crash. Register a scanner that shows it every function you keep:

```rust
use perry_ffi::{gc_register_mutable_root_scanner, iter_handles_of_mut, GcRootVisitor};

pub struct Emitter { listeners: Vec<i64> }   // closure pointers

fn scan(visitor: &mut GcRootVisitor<'_>) {
    iter_handles_of_mut::<Emitter, _>(|emitter| {
        for listener in &mut emitter.listeners {
            visitor.visit_i64_slot(listener);
        }
    });
}

fn ensure_scanner() {
    gc_register_mutable_root_scanner(scan);
}
```

Call `ensure_scanner()` before you store a callback, every time: each JavaScript thread (the main
one, a `Worker`, `perry/thread`) has a heap and a list of scanners of its own, and a second call on
the same thread does nothing. To call a callback, use
`JsClosure::from_raw(pointer).call1(argument)`.

## Phones and other Apple systems

Each target can have a crate of its own, so one package can use Swift on iOS and Java on Android:

```json
"targets": {
  "ios":     { "crate": "crate-ios", "lib": "libreview.a", "frameworks": ["StoreKit"] },
  "macos":   { "crate": "crate-ios", "lib": "libreview.a", "frameworks": ["StoreKit"] },
  "android": { "crate": "crate-android", "lib": "libreview.a" },
  "linux":   { "crate": "crate-stub", "lib": "libreview.a" }
}
```

- **Swift**: write functions with `@_cdecl("name")`, compile them with `swiftc` in `build.rs`, and
  call them from Rust as `extern "C"`.
- **Java**: use the `jni` crate. `com.perry.app.PerryBridge.getActivity()` returns the activity. A
  Java library must also be in the Gradle file of the app, so tell your users.
- **Other systems**: a crate that returns an error, so that the program still builds.

You need the Rust target, for example `rustup target add aarch64-apple-ios`, and the SDK of the
system. [`perry-appstore-review`](https://github.com/PerryTS/appstorereview) is a complete example;
[`tursodb-bindings`](https://github.com/PerryTS/tursodb-bindings) and
[`iroh-bindings`](https://github.com/PerryTS/iroh-bindings) are examples for desktop and server.

## If something is missing

If `perry-ffi` does not have what you need, [open an issue](https://github.com/PerryTS/perry/issues/new)
that says what the binding does and what is missing.
