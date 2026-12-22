# `perry.nativeLibrary` manifest — spec v1

> **New here?** Start with [Native Bindings — Overview](overview.md)
> for the architectural picture and the
> [Authoring Guide](authoring-guide.md) for a step-by-step that uses
> this manifest. This page is reference-grade detail.

This page is the authoritative spec for the `perry.nativeLibrary`
field a native-bindings package declares in its `package.json`. The
Perry compiler reads this manifest at resolve time and uses it to:

1. Decide whether the import is "native" (calls into a Rust
   `staticlib`) vs. plain TypeScript / JavaScript.
2. Map TypeScript-side function calls onto the right
   `extern "C"` symbol with the right calling convention.
3. Pull the right `.a` archive into the link line, with the right
   frameworks / system libs / pkg-config dependencies for the
   user's compile target.

A companion JSON schema lives at
[`docs/api/manifest.schema.json`](../../api/manifest.schema.json) for
editor validation.

## Versioning

The schema is versioned via the `abiVersion` field. Every wrapper
declares which `perry-ffi` ABI it was built against:

```json
{
  "perry": {
    "nativeLibrary": {
      "abiVersion": "0.5",
      "...": "..."
    }
  }
}
```

The `perry` binary refuses to load a wrapper whose declared
`abiVersion` admits no manifest ABI that build implements (see
[`abiVersion`](#abiversion) below).

**Transitional rule for the v0.5.x cycle**: missing `abiVersion`
is allowed but emits a warning naming the package and pointing at
this spec. From v0.6.0 onwards it becomes a hard error.

See [`docs/src/native-libraries/abi.md`](abi.md) for what the v0.5
ABI surface actually contains.

## Top-level shape

```jsonc
{
  "perry": {
    "nativeLibrary": {
      // Required from v0.6.0; warning-only in v0.5.x.
      "abiVersion": "0.5",

      // FFI function declarations — what TypeScript-side
      // call sites bind to. See "Functions" below.
      "functions": [
        { "name": "js_my_thing", "params": ["string"], "returns": "string" }
      ],

      // Per-target build configuration. Optional; if omitted, no
      // crate is built and the wrapper is purely a `.d.ts`-style
      // declaration of pre-built symbols (rare).
      "targets": {
        "macos":     { "...": "..." },
        "ios":       { "...": "..." },
        "linux":     { "...": "..." },
        "windows":   { "...": "..." },
        "android":   { "...": "..." },
        "web":       { "...": "..." },
        "harmonyos": { "...": "..." },
        "tvos":      { "...": "..." },
        "watchos":   { "...": "..." },
        "visionos":  { "...": "..." }
      }
    }
  }
}
```

## `abiVersion`

Semver string (e.g. `"0.6"`, `"0.5"`, `"^0.5"`).

The manifest ABI is a `major.minor` version: the parameter and return
descriptors this page lists, with the `perry-ffi` major.minor of the same
number. It is not the version of the `perry` compiler. Each Perry build
implements one current ABI and still loads a range of older ones:

| ABI | Adds |
|---|---|
| 0.5 | every descriptor not listed below |
| 0.6 | `bytes`, `number?` / `f64?` (current) |

The compiler reads `abiVersion` as a range; a bare version gets a caret, as
in Cargo, so under major 0 `"0.5"` means `0.5.x` and `"0.6"` means `0.6.x`.
The patch carries no ABI meaning. The range must admit an ABI this build
loads (today 0.5 and 0.6); the wrapper then gets the newest one it admits.
A descriptor newer than that ABI is an error, so a wrapper that uses
`bytes` declares `"0.6"`. A missing `abiVersion` is read as the oldest ABI
the build loads.

A range that admits none aborts compilation with:

```
error: native library `<package>` declares native ABI "0.7", but this Perry
       build implements native ABI 0.6 and loads packages declaring ABI 0.5
       through 0.6. Update Perry or the package.
```

## `programAccess`

Optional. The one value is `"handed"`: the library reaches program values
only through what its calls are handed, that is its `jsvalue`, `ptr` and
`promise` arguments and the arguments of closures it was handed. A `bytes` or
`f64?` argument hands nothing: the library gets the bytes or the number, never
the value they came from, so the compiler keeps every fact about that value
across the call. Declare a byte argument the library only reads as `bytes` and
an optional number as `f64?`, not as `ptr` or `jsvalue`. It looks up no property by name,
reads no global and calls nothing it was not handed.

With the declaration the compiler treats what a call returns, settles its
promise with or throws as a value the library made or was handed. Without
it the library is unknown code: a call that passes or returns a `jsvalue`
can reach any object of the program.

The declaration is verified when the library is linked. The compiler follows
the references from the archive's entry points and checks every runtime
entry they reach. An entry that runs a property lookup, reads a global or
calls by name (for example `js_object_get_field_by_name`,
`js_runtime_state_key_get`, `js_json_stringify`), or one that is no part of
the `perry-ffi` surface, is a compile error that names the entry and the
function it is reached from. Any other value of the key is an error too.

A runtime entry here is any `js_*` / `perry_*` symbol, or an import that the
runtime archives of the link define. The runtime archives also define names
that are no part of the runtime: the C math names (`acos`, `pow`, ...), the
compiler's arithmetic helpers and the C libraries they bundle. Such an import
is decided by the code it resolves to, followed the same way through the
runtime archives: it is allowed when that code refers to no storage (nothing
writable, nothing thread-local) and to no `js_*` / `perry_*` entry but an
allowed one, so it computes from its arguments only. The walk ends at the
panic handler: the runtime is built with `panic = "abort"`, so a panic (a
failed bounds check in a math kernel) ends the process. One that keeps state,
for example a bundled allocator, is refused. An import that no runtime
archive defines is the system's and is not checked.

The allowed `js_*` / `perry_*` entries make ordinary
objects, Arrays, Errors, Promises and byte views, each with its intrinsic
prototype. `js_object_alloc` takes a class id, which can select a class of
the program, and `js_array_push` runs the `push` of a Proxy or of an Array
subclass it is given, so neither is allowed; `js_object_alloc_with_shape`
and `js_array_alloc` are. A shared object cannot be verified and is refused.

## `functions`

Array of function declarations. Each entry binds a TypeScript-visible
name to an `extern "C"` symbol exported by the wrapper's staticlib.

| Field    | Type            | Required | Notes                                         |
|----------|-----------------|----------|-----------------------------------------------|
| `name`   | string          | yes      | Symbol name (Perry prepends an underscore on macOS). |
| `params` | ABI descriptor[] | yes     | Parameter ABI descriptors — see "Param types" below. |
| `returns`| ABI descriptor   | yes     | Return ABI descriptor — see "Return types" below. |

ABI descriptors describe the native calling convention, not the
TypeScript type system. Perry keeps three layers separate:

- JS-visible values (`number`, `string`, opaque handles, promises)
- native ABI descriptors in the manifest (`f32`, `usize`, `buffer+len`)
- lowered LLVM/C ABI slots (`double`, `i64`, `ptr`, etc.)

Existing string spellings remain valid. The canonical descriptor
vocabulary is:

```text
jsvalue, string, json, bool, i8, i16, i32, i64, i64_str,
u8, byte, u16, u32, u64, isize, usize, f32, f64, number, f64?, number?,
ptr, buffer_len, buffer+len, bytes, handle<T>,
promise<T>, pod, void
```

`number` is a compatibility alias for `f64` and `number?` for `f64?`; `js_value` and `boolean`
are compatibility aliases for `jsvalue` and `bool`. Bare `handle` is
the same as an untyped `handle<T>`. Bare `promise` is the same as
`promise<jsvalue>`. Unlike handles and promises, `pod` has no
string-only spelling; use object form so the field order and scalar ABI
types are explicit. `json` is parameter-only: it serializes its argument
with `JSON.stringify` at the callsite and passes the result in a
`string`-shaped slot (see "Param types").

Descriptors with metadata may also use object form:

```json
{ "kind": "handle", "type": "MyThing" }
{
  "kind": "handle",
  "type": "MyThing",
  "ownership": "owned",
  "nullable": true,
  "thread": "creator",
  "finalizer": "my_thing_free",
  "debugName": "MyThing"
}
{ "kind": "promise", "result": "jsvalue" }
{ "kind": "promise", "result": "void", "rejects": "error" }
{ "kind": "buffer+len" }
{
  "kind": "pod",
  "name": "Packet",
  "source": "./src/native.ts#Packet",
  "fields": [
    { "name": "tag", "type": "u8" },
    { "name": "count", "type": "usize" },
    { "name": "weight", "abi": { "kind": "f32" } }
  ]
}
```

Structured handles are GC-managed Perry native handle objects on the
JavaScript side. They are opaque and branded; user code cannot forge a
valid handle by passing a number or ordinary object. Use `"ptr"` only
when you intentionally want the raw pointer payload escape hatch.

Handle fields:

| Field | Values | Default | Notes |
|---|---|---|---|
| `type` | string | untyped | Branded handle type. Legacy `"handle<T>"` maps here. |
| `ownership` | `"borrowed"` / `"owned"` | `"borrowed"` | Owned return handles may run a native finalizer. Params may not declare finalizers. |
| `nullable` | boolean | `false` | Nullable handles may wrap a null resource pointer and unwrap to `0`. Non-null descriptors reject null handles. |
| `thread` | `"any"` / `"main"` / `"creator"` | `"any"` | Runtime validation rejects use from the wrong thread. |
| `finalizer` | symbol string | none | Valid only on owned return handles. The symbol must have `void(ptr, ptr)` ABI and must not call Perry JS APIs during GC. |
| `debugName` | string | `type` or `"handle"` | Stored inline for diagnostics. |

POD descriptors are parameter-only. A POD parameter describes one
closed JavaScript object shape that Perry can copy into verifier-backed
C-layout storage and pass to native code as a pointer. The `fields`
array is ordered, and field order is part of the ABI. Each field must
have a non-empty `name` and exactly one of `type` or `abi`.

Instead of repeating the record, `source` may reference an exported
`pod<T>` alias in the same package:

```json
{ "kind": "pod", "source": "./src/native.ts#Packet" }
```

The path must be package-relative and cannot escape the package. Perry derives
the ordered fields from source during compilation and `perry native validate`.
When both `source` and `fields` are present, they must match recursively;
width, signedness, field order, and nested-record drift are reported before
native code is called. A source without `#ExportName` uses the descriptor's
`name`. The referenced declaration must be an exported, non-generic `pod<T>`
alias whose record is closed and contains no optional, managed, or pointerful
fields.

POD field types are restricted to numeric ABI scalars that have stable
C layout:

```text
i8, i16, i32, i64, u8, byte, u16, u32, u64, isize, usize,
f32, f64, number, buffer_len, handle_id, nested pod
```

`byte` aliases `u8`, `number` aliases `f64`, and `buffer_len` is a `u32`
byte-length scalar. `handle_id` is a pointer-free integer identifier; it is
not an owned or borrowed `handle`.
Dynamic or pointerful descriptors such as `jsvalue`, `string`, `json`,
`bool`, `ptr`, `buffer+len`, `handle`, `promise`, and
`void` are rejected in POD fields.

### Param types

| Manifest descriptor | Maps to Rust signature | TypeScript callsite view |
|---|---|---|
| `"jsvalue"` | `f64` (`perry_ffi::JsValue::from_abi`) | raw Perry NaN-boxed value |
| `"string"` | `*const StringHeader` | `string` |
| `"json"` | `*const StringHeader` | any JSON-serializable value (`JSON.stringify`d at the callsite) |
| `"bool"` | `i32` truthy flag | `boolean` |
| `"i8"` | `i8` | checked signed 8-bit `number` |
| `"i16"` | `i16` | checked signed 16-bit `number` |
| `"i32"` | `i32` | checked signed 32-bit `number` |
| `"i64"` | `i64` | checked safe-integer `number` |
| `"u8"` / `"byte"` | `u8` | checked unsigned 8-bit `number` |
| `"u16"` | `u16` | checked unsigned 16-bit `number` |
| `"u32"` | `u32` | checked unsigned 32-bit `number` |
| `"u64"` | `u64` | checked non-negative safe-integer `number` |
| `"isize"` | `isize` | checked pointer-sized signed safe-integer `number` |
| `"usize"` | `usize` | checked pointer-sized unsigned safe-integer `number` |
| `"f32"` | `f32` | `number` narrowed to 32-bit float |
| `"f64"` / `"number"` | `f64` | `number` |
| `"f64?"` / `"number?"` | `f64` | `number` or `undefined` (ABI 0.6): a number arrives as its `f64` value, `undefined` (and an omitted argument) as the bits `0x7FFC_0000_0000_0001` (`perry_ffi::optional_number` reads it as `Option<f64>`); anything else throws a `TypeError` |
| `"ptr"` | `i64` raw boxed pointer payload | raw pointer escape hatch |
| `"buffer_len"` | `u32` byte length | `number` |
| `"buffer+len"` | `(*const u8, usize)` | one `ArrayBuffer` or `ArrayBufferView` (every typed array, `DataView`, `Buffer`, subarrays): pointer = the view's first byte (`byteOffset` applied), length = `byteLength`, no copy |
| `{ "kind": "buffer+len", "nullable": true }` | `(*const u8, usize)` | the same, and `null`/`undefined`/an omitted argument pass `(NULL, 0)`; without `nullable` they throw a `TypeError` |
| `"bytes"` | `(*const u8, usize)` | a read-only byte span (ABI 0.6): the window of the strict `"buffer+len"`, anything else (`null`, `undefined`, an omitted argument included) throws a `TypeError`. The native code reads the bytes before it returns (`perry_ffi::bytes::param` lends them for a `no_gc` scope); it writes no byte and keeps neither the bytes nor their address |
| `"handle"` / `"handle<T>"` | `i64` unwrapped resource pointer | opaque native handle |
| `"promise"` / `"promise<T>"` | `i64` promise handle | `Promise` handle metadata |
| `{ "kind": "pod", ... }` | pointer to C-layout record storage | one object-shaped argument |

### Return types

| Manifest descriptor | Rust signature | TypeScript view |
|---|---|---|
| `"jsvalue"` | `-> f64` (`JsValue::to_abi`); never `-> JsValue`, which returns in an integer register the caller does not read | raw Perry NaN-boxed value |
| `"bytes"` | `-> f64` | `Uint8Array` (ABI 0.6). The native code returns a `Uint8Array` it made (`perry_ffi::bytes::from_slice(Brand::Uint8Array, ..)`); the program receives a plain copy over an `ArrayBuffer` of its own. Any other value (a `Buffer` included) throws a `TypeError` |
| `"string"` | `-> *const u8` *(see note)* | `string` |
| `"ptr"` | `-> *const u8` *(see note)* | `string` legacy pointer return |
| `"i64_str"` | `-> i64` | `string` (the `i64` is a `*StringHeader`) |
| `"bool"` | `-> i32` | `boolean` |
| `"i8"` | `-> i8` | `number` |
| `"i16"` | `-> i16` | `number` |
| `"i32"` | `-> i32` | `number` |
| `"i64"` | `-> i64` | `number` |
| `"u8"` / `"byte"` | `-> u8` | `number` |
| `"u16"` | `-> u16` | `number` |
| `"u32"` | `-> u32` | `number` |
| `"u64"` | `-> u64` | `number` |
| `"isize"` | `-> isize` | `number` |
| `"usize"` | `-> usize` | `number` |
| `"f32"` | `-> f32` | `number` via explicit `f32 -> f64` materialization |
| `"f64"` / `"number"` | `-> f64` | `number` |
| `"buffer_len"` | `-> u32` | `number` |
| `"handle"` / `"handle<T>"` | `-> i64` resource pointer | opaque native handle object |
| `"promise"` / `"promise<T>"` | `-> i64` | JavaScript `Promise` |
| `"void"` | `-> ()` | `undefined` |

Signed and unsigned 64-bit returns (including `isize`/`usize`) are checked
before becoming a TypeScript `number`. A value outside JavaScript's exact
safe-integer range throws a `RangeError`; Perry never silently rounds it.

> Note on `"string"` vs. `"i64_str"`: both produce a string on the
> TypeScript side, but they differ in how Rust returns the pointer.
> Use `"string"` / `"ptr"` when your `extern "C" fn` is declared
> `-> *const u8` (or `*const StringHeader`); use `"i64_str"` when
> it's `-> i64` and the value happens to be a `StringHeader` address
> (closes [#222]).

`"void"` is valid only as a return descriptor. `"buffer+len"`,
`"f64?"`, `"json"` and `{ "kind": "pod", ... }` are valid only as parameter
descriptors:
`"buffer+len"` expands one JavaScript argument into two native ABI
slots, while `pod` lowers one object-shaped argument to a pointer to
verifier-backed C-layout storage.

> Note on `"json"`: the callsite runs the JavaScript argument through
> `JSON.stringify` and passes the resulting `*const StringHeader` in a
> single ABI slot — the exact wire shape of a `"string"` param, so the
> native side reads it with `read_string` and `serde_json`-deserializes
> it unchanged (no binding Rust change versus a `"string"` param). Use it
> for descriptor-object arguments where `"string"` would reject the live
> object. It is opt-in and param-only, so real-string `"string"` params
> keep their strict non-string-rejecting check.

Native-only numeric descriptors (`i8` through `i64`, `u8` through `u64`,
`isize`, `usize`, `f32`,
`buffer_len`) render as TypeScript `number`. Handles remain opaque
GC-managed values, even though native functions still receive and
return raw `i64` resource pointers at the ABI boundary. POD parameters
remain ordinary JavaScript objects at the boundary; guarded hot paths
may pass native record storage directly, and dynamic values fall back to
validated object-field materialization.
Promises remain JavaScript promises; the optional `promise<T>` result
metadata is currently recorded in compiler proof artifacts rather
than changing the runtime ABI.

A library that settles its promises with perry-ffi's `reject_string` may
say what a rejection is: `{ "kind": "promise", "result": "void", "rejects":
"error" }`. The rejection is then an `Error` made from a message
(`Error.prototype`, own `message` and `stack`, no `code`). The default,
`"any"`, says nothing. It is valid only on a return. The runtime checks the
reason where the promise is rejected, in every build: any other reason reaches
the program as a `TypeError` that names the function and the declaration.
`PERRY_VERIFY_FACTS` builds stop there instead, and check the declared result
too.

## `targets.<target>`

Per-target build configuration. The `<target>` key is one of:
`macos`, `ios`, `linux`, `windows`, `android`, `web`, `harmonyos`,
`tvos`, `watchos`, `visionos`. Simulator variants use the same key
as their device counterpart (`ios` covers both `ios-simulator` and
`ios`).

| Field           | Type             | Required | Notes |
|-----------------|------------------|----------|-------|
| `crate`         | path string      | yes\*    | Path (relative to package.json) to the Cargo crate that produces the staticlib. Required when `prebuilt` is absent. |
| `lib`           | string           | yes\*    | Library name (without the `lib` prefix or `.a` extension). Required when `prebuilt` is absent. |
| `frameworks`    | array of string  | no       | Apple-only — system frameworks to pass to `clang -framework` (resolved from the SDK's `System/Library/Frameworks`). |
| `optionalFrameworks` | array of string | no  | Apple-only — vendored third-party frameworks linked **only** when `frameworksEnv` resolves to a directory containing them. `-framework <name>` per entry. Static frameworks only (see below). Snake_case `optional_frameworks` also accepted. |
| `frameworksEnv` | string           | no       | Name of an env var that points at the directory holding `optionalFrameworks`. When set + the path is a directory, `-F <dir>` is added to the link line; when unset, the optional frameworks are skipped silently. Snake_case `frameworks_env` also accepted. |
| `libs`          | array of string  | no       | System libraries to pass to the linker (`-lcurl`, etc.). |
| `libDirs`       | array of paths   | no       | Extra linker search paths. Emitted before `libs` as `-L<dir>` (or `/LIBPATH:<dir>` on Windows MSVC). Relative entries resolve against `package.json`. |
| `pkgConfig`     | array of string  | no       | pkg-config package names. The compiler runs `pkg-config --libs` and forwards the output. |
| `available`     | boolean          | no       | Set `false` when the package intentionally does not ship this target. Perry skips it without requiring `crate` / `lib` / `prebuilt`. |
| `unavailableReason` | string       | no       | Optional diagnostic text shown when `available: false`. Snake_case `unavailable_reason` also accepted. |
| `resources`     | array of paths   | no       | Native resource files/directories copied into `NativeLibraries/<package>/` in the target bundle or output staging directory. |
| `shaderOutputs` | array of paths   | no       | Precompiled shader/resource files copied into `NativeLibraries/<package>/`. Snake_case `shader_outputs` also accepted. |
| `backends`      | object           | no       | Backend-specific packaging blocks for `metal`, `vulkan`, and `d3d12`; see below. |
| `swift_sources` | array of paths   | no       | Swift sources to compile via `swiftc` and link in. Used by SwiftUI wrappers. |
| `metal_sources` | array of paths   | no       | Metal shader sources to compile via `xcrun metal` into `<app>.app/default.metallib`. |
| `prebuilt`      | path string      | no       | Path (relative to package.json) to a pre-built `.a` archive. When present, Perry uses this instead of running `cargo build`. |

When both `prebuilt` and `crate`/`lib` are absent for the user's
compile target, the wrapper is silently skipped on that target —
useful for platform-specific bindings that only exist on macOS, etc.

### Backend packaging (`backends`)

`targets.<target>.backends` describes backend-owned packaging without
adding app-specific graphics APIs to Perry. The keys are:

| Backend | Valid target keys |
|---------|-------------------|
| `metal` | `macos`, `ios`, `tvos`, `watchos`, `visionos` |
| `vulkan` | `macos`, `linux`, `windows`, `android`, `harmonyos` |
| `d3d12` | `windows` |

Unsupported combinations fail during manifest parsing or
`perry native validate`, before any SDK-specific tool is invoked.

Each backend block accepts:

| Field | Type | Notes |
|-------|------|-------|
| `available` | boolean | Set `false` to document an intentionally unavailable backend for that target. |
| `unavailableReason` | string | Optional skip reason. Snake_case alias accepted. |
| `prebuilt` | path string | Backend-specific archive linked in addition to the target-level archive. |
| `frameworks` | array of string | Apple framework names for Metal packaging. |
| `libs` | array of string | System libraries such as `vulkan`, `d3d12`, `dxgi`, `dxguid`. |
| `libDirs` | array of paths | Extra backend library search paths. |
| `pkgConfig` | array of string | Backend pkg-config packages. |
| `shaderSources` | array of paths | Source shaders that require backend tools (`xcrun metal`, `glslc`, `dxc`) when Perry packages them. Snake_case alias accepted. |
| `shaderOutputs` | array of paths | Precompiled shader outputs (`.metallib`, `.spv`, `.dxil`, `.cso`) copied into the target bundle or output staging directory. Snake_case alias accepted. |
| `resources` | array of paths | Backend-owned resource files/directories copied into `NativeLibraries/<package>/<backend>/`. |
| `package` | object | Optional descriptive metadata: `name`, `version`, `kind`. Perry writes it to `NativeLibraries/<package>/<backend>/perry-backend-package.json`; native code owns interpretation. |

Example:

```json
"targets": {
  "macos": {
    "prebuilt": "./prebuilt/macos/libdemo.a",
    "backends": {
      "metal": {
        "frameworks": ["Metal", "QuartzCore"],
        "shaderSources": ["shaders/default.metal"],
        "shaderOutputs": ["prebuilt/default.metallib"],
        "resources": ["resources/metal"],
        "package": {
          "name": "demo-metal",
          "version": "1.0.0",
          "kind": "metallib"
        }
      },
      "vulkan": {
        "libs": ["vulkan"],
        "shaderOutputs": ["prebuilt/default.spv"]
      }
    }
  },
  "windows": {
    "prebuilt": "./prebuilt/windows/demo.lib",
    "backends": {
      "d3d12": {
        "libs": ["d3d12", "dxgi", "dxguid"],
        "shaderOutputs": ["prebuilt/default.dxil"]
      },
      "vulkan": {
        "libs": ["vulkan-1"],
        "shaderOutputs": ["prebuilt/default.spv"]
      }
    }
  }
}
```

For Apple app-bundle targets, Metal shader sources are compiled into
`default.metallib`. Set `PERRY_XCRUN=/path/to/fake-or-real-xcrun` to
override tool discovery in tests. Vulkan shader sources are compiled
with `glslc` into `NativeLibraries/<package>/vulkan/<source>.spv`;
set `PERRY_GLSLC=/path/to/glslc` to override discovery. D3D12 shader
sources are compiled with `dxc` into
`NativeLibraries/<package>/d3d12/<source>.dxil`; set
`PERRY_DXC=/path/to/dxc` to override discovery. If your shader build
needs custom profiles, entry points, or flags, ship prebuilt
`shaderOutputs` from your package build instead.

### Vendored frameworks (`optionalFrameworks` + `frameworksEnv`)

Some Apple SDKs can't be redistributed through npm (licensing) or
are too large to vendor — GoogleSignIn is the canonical example. For
these, the wrapper declares the SDK's framework name(s) in
`optionalFrameworks` and the name of an environment variable in
`frameworksEnv`. The app developer builds/downloads the framework
locally, points the env var at the directory holding it, and Perry's
linker adds `-F <dir>` plus `-framework <name>` for each entry.

```json
"targets": {
  "ios": {
    "crate": "crate-ios",
    "lib": "perry_google_auth",
    "optionalFrameworks": ["GoogleSignIn"],
    "frameworksEnv": "PERRY_GOOGLE_SIGN_IN_FRAMEWORK_DIR"
  }
}
```

```bash
PERRY_GOOGLE_SIGN_IN_FRAMEWORK_DIR=/path/to/Frameworks \
  perry compile app.ts --target ios
```

When the env var is **unset** (or points at a non-directory), the
optional frameworks are skipped silently. This pairs with a Swift
bridge guarded by `#if canImport(GoogleSignIn)`: the no-SDK fallback
compiles and the binary still links, returning a runtime
"framework not linked" result instead of failing with undefined
symbols. The same `build.rs` opt-in (`-F $DIR` to `swiftc`) must
gate the bridge's compile so both halves agree.

**Project-relative `framework_dir` (survives `perry publish`).** The
env var works for local `perry compile`, but `perry publish` uploads
the project to a remote build worker where the dev's shell env
doesn't transfer and an absolute local path wouldn't exist anyway.
For the round-trip, declare the framework search dir **relative to
the project root** in `perry.toml`:

```toml
[google_auth]
framework_dir = "vendor/google-sign-in/frameworks"   # relative to perry.toml
```

Perry resolves it to an absolute path and exports it as the
package's `frameworksEnv` before building the wrapper crate — on the
local machine **and** on the worker — and `perry publish` forces the
directory into the upload tarball (even though it holds the static
archive binary, which the default binary-artifact exclusion would
otherwise drop). Precedence is **explicit env var > `framework_dir`**,
so existing local setups are unchanged. Issue #1303.

**Contract — static frameworks only.** `-framework` links the
archive directly; Perry does **not** embed the `.framework` into
`<app>.app/Frameworks/` or add an `@executable_path/Frameworks`
rpath. A dynamic framework would link but fail to load at runtime.
Vendor a statically-linked `.framework` (or a `.xcframework` slice
containing a static Mach-O). Embedding dynamic frameworks and their resource
bundles remains unsupported. Closed issue #1304 implemented the optional
static-framework link path described above; it does not track dynamic
embedding.

## Resolution

1. The user writes `import { foo } from "@perryts/iroh"`.
2. Perry resolves `@perryts/iroh` against `node_modules/`. If a
   matching directory has a `perry.nativeLibrary` manifest in its
   `package.json`, **this file's spec applies** and the wrapper is
   used.
3. If `node_modules/<name>/` exists *without* a manifest, the import
   falls through to V8 (existing behavior — TypeScript / JavaScript
   package).
4. If no `node_modules` entry matches, Perry consults its
   built-in well-known bindings table (see #466 Phase 4) — the
   same spec applies to the bundled wrapper.
5. None of the above match → resolution error.

A wrapper installed in `node_modules` always beats the well-known
table — that's how users override a bundled binding with a fork or
a beta version.

## Reference example

Illustrative minimal package—three FFI functions, two targets. It matches the
`perry-ext-dotenv` shape:

```json
{
  "name": "@perryts/dotenv",
  "version": "0.5.0",
  "perry": {
    "nativeLibrary": {
      "abiVersion": "0.5",
      "functions": [
        { "name": "js_dotenv_config",      "params": [],          "returns": "number" },
        { "name": "js_dotenv_config_path", "params": ["string"],  "returns": "number" },
        { "name": "js_dotenv_parse",       "params": ["string"],  "returns": "string" }
      ],
      "targets": {
        "macos":   { "crate": "native/macos",   "lib": "perry_ext_dotenv" },
        "linux":   { "crate": "native/linux",   "lib": "perry_ext_dotenv" }
      }
    }
  }
}
```

A larger reference is Bloom Engine's manifest (~230 functions,
6 targets, frameworks + metal_sources) in the `bloom` repo.

## Compatibility & migration

The manifest schema is itself versioned by `abiVersion`. The major
version of `perry-ffi` is the major version of this manifest spec —
they move in lockstep:

- **0.5.x** — current; `abiVersion` is recommended but optional.
- **ABI 0.6** (current): the read-only byte span `bytes` (as a return, a
  fresh `Uint8Array`), a promise's `rejects`, and the optional
  number `f64?` / `number?`. 0.5 wrappers keep loading.
- **0.6.0** — `abiVersion` becomes required; missing field is a
  hard resolution error.
- **1.0.0** — first stable release; backwards-compat guarantees
  begin.

Anything not documented on this page (custom keys, undocumented
`returns` values) is **unsupported** and may break between releases. Open a
[new Perry issue](https://github.com/PerryTS/perry/issues/new) for an addition;
closed [#466] remains the v1 design record.

[#222]: https://github.com/PerryTS/perry/issues/222
[#466]: https://github.com/PerryTS/perry/issues/466
