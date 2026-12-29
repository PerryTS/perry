# The Manifest of a Native Binding

A package with native code describes it under `perry.nativeLibrary` in its `package.json`: which
functions the library has, how values are passed, and what to link on each system. This page is
the reference; [Write a native binding](authoring-guide.md) shows how to start.

```json
{
  "name": "@example/hash",
  "version": "1.0.0",
  "perry": {
    "nativeLibrary": {
      "abiVersion": "0.6",
      "functions": [
        { "name": "js_hash_fast", "params": ["bytes"], "returns": "u32" },
        { "name": "js_hash_file", "params": ["string"], "returns": "promise" }
      ],
      "targets": {
        "macos":   { "crate": "native", "lib": "libexample_hash.a" },
        "linux":   { "crate": "native", "lib": "libexample_hash.a", "libs": ["m"] },
        "windows": { "prebuilt": "./prebuilt/windows/example_hash.lib" }
      }
    }
  }
}
```

A [JSON schema](https://github.com/PerryTS/perry/blob/main/docs/api/manifest.schema.json) checks it
in an editor. `perry native validate` checks it against the library.

## `abiVersion`

The version of the types on this page that the package uses. It is not the version of Perry.

| Version | Types |
|---|---|
| `"0.5"` | All but those below |
| `"0.6"` | Also `bytes`, `f64?` and `number?` |

Perry loads both. It is a version range as in Cargo: `"0.5"` means `0.5.x`. The build stops if Perry
does not know the version, or if a function uses a type that is newer than the version. Without
`abiVersion` Perry assumes `0.5` and prints a warning.

## `functions`

| Field | What it is |
|---|---|
| `name` | The name of the function in the library |
| `params` | The type of each argument |
| `returns` | The type of the result |

A type is a word such as `"u32"`, or an object such as `{ "kind": "promise", "result": "string" }`.
It says how the value reaches the native function. In TypeScript a `u32` is still a `number`.

### Arguments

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

An argument that does not fit an integer type throws an error, it is never cut off.

### Results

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

A 64-bit result that a `number` cannot hold exactly throws a `RangeError`.

### Handles

A handle is an object without fields that stands for something on the native side. A program cannot
make one up. Instead of the word `"handle"` you can write an object:

| Field | Values | Default | What it does |
|---|---|---|---|
| `type` | a name | none | Handles of another type are refused |
| `ownership` | `"borrowed"`, `"owned"` | `"borrowed"` | An owned result can have a `finalizer` |
| `finalizer` | a function name | none | Frees the thing once the program no longer uses the handle. Only for owned results |
| `nullable` | `true`, `false` | `false` | Allow a null pointer |
| `thread` | `"any"`, `"main"`, `"creator"` | `"any"` | Refuse use on another thread |
| `debugName` | a name | the type | Name in error messages |

The finalizer has the C type `void (void *, void *)`. It runs during garbage collection, so it must
only free native memory and never call Perry.

### Promises

`{ "kind": "promise", "result": "void", "rejects": "error" }` says that every rejection comes from
`reject_string`, so that it is an `Error` with a message and no `code`. If the library rejects with
something else, the program gets a `TypeError` that names the function. Leave `rejects` out if you
are not sure.

### Records

A `pod` argument passes an object as a pointer to a C struct. The order of the fields matters:

```json
{
  "kind": "pod",
  "name": "Packet",
  "fields": [
    { "name": "tag", "type": "u8" },
    { "name": "count", "type": "usize" },
    { "name": "weight", "type": "f32" }
  ]
}
```

- A field is a number type, `buffer_len`, `handle_id` (a number, not a handle) or another `pod`.
- `"source": "./src/native.ts#Packet"` takes the fields from an exported
  [`pod<T>`](../language/native-values.md) type of the package. If you give both, they must agree.
- A `pod` is for arguments only, as are `json`, `buffer+len` and `f64?`.

## `programAccess`

`"programAccess": "handed"` promises that the library touches only the values that its calls give it.
Perry can then optimize the rest of the program better. Leave it out if the library reads properties
by name, uses globals, or calls functions it was not given.

Perry checks the promise when it links: a library that calls a runtime function outside of what is
allowed stops the build, with the name of that function. The check needs a static library.

An argument that the library only reads should be `bytes`, not `ptr`, and an optional number `f64?`,
not `jsvalue`: such an argument gives the library no value of the program.

## `targets`

The keys are `macos`, `ios`, `linux`, `windows`, `android`, `web`, `harmonyos`, `tvos`, `watchos` and
`visionos`. A simulator uses the key of its device. On a system without an entry nothing is linked.

| Field | What it does |
|---|---|
| `crate` | Directory of the Rust crate to build |
| `lib` | File name of the library that the crate makes, such as `libhash.a` or `hash.lib` |
| `prebuilt` | A ready-made library, used instead of `crate` and `lib` |
| `libs` | System libraries to link |
| `libDirs` | Directories to search for them |
| `pkgConfig` | Packages to ask `pkg-config` for |
| `frameworks` | Apple frameworks to link |
| `optionalFrameworks`, `frameworksEnv` | [Frameworks that the user provides](#frameworks-that-the-user-provides) |
| `available`, `unavailableReason` | `false` says that the package does not support this system, and why |
| `resources` | Files copied into `NativeLibraries/<package>/` of the app |
| `shaderOutputs` | The same, for compiled shaders |
| `backends` | [Settings for a graphics API](#graphics) |
| `swift_sources` | Swift files to compile. watchOS only |
| `metal_sources` | Metal shaders to compile into the app. iOS, tvOS, watchOS and visionOS |

Paths start at the directory of `package.json`. `crate` and `lib` always go together.

### Graphics

A library that draws with Metal, Vulkan or Direct3D 12 lists what each of them needs:

```json
"macos": {
  "prebuilt": "./prebuilt/macos/libdemo.a",
  "backends": {
    "metal": {
      "frameworks": ["Metal", "QuartzCore"],
      "shaderSources": ["shaders/default.metal"]
    },
    "vulkan": { "libs": ["vulkan"], "shaderOutputs": ["prebuilt/default.spv"] }
  }
}
```

| Backend | Systems | `shaderSources` are compiled with |
|---|---|---|
| `metal` | macOS, iOS, tvOS, watchOS, visionOS | `xcrun metal` |
| `vulkan` | macOS, Linux, Windows, Android, HarmonyOS | `glslc` |
| `d3d12` | Windows | `dxc` |

A backend takes `available`, `unavailableReason`, `prebuilt`, `frameworks`, `libs`, `libDirs`,
`pkgConfig`, `shaderSources`, `shaderOutputs`, `resources`, and `package` with a `name`, `version` and
`kind` for the library itself to read. Its files go to `NativeLibraries/<package>/<backend>/`. If a
shader needs special options, compile it yourself and use `shaderOutputs`.
[Environment variables](../cli/environment.md) can name other shader compilers.

### Frameworks that the user provides

Some Apple SDKs, such as GoogleSignIn, may not be put into an npm package. Name the framework and a
variable that says where it is:

```json
"ios": {
  "crate": "crate-ios",
  "lib": "libperry_google_auth.a",
  "optionalFrameworks": ["GoogleSignIn"],
  "frameworksEnv": "PERRY_GOOGLE_SIGN_IN_FRAMEWORK_DIR"
}
```

The user sets the variable to the directory with the framework. Without it, the framework is not
linked and the build goes on, so guard the Swift code with `#if canImport(GoogleSignIn)`.

For `perry publish`, which builds on another machine, the user names the directory in `perry.toml`
instead, and Perry uploads it too. The variable wins if both are set:

```toml
[google_auth]
framework_dir = "vendor/google-sign-in/frameworks"
```

Only static frameworks work. Perry does not copy a dynamic one into the app.

## Which package an import finds

1. A package that Perry [has built in](overview.md#packages-that-perry-has-built-in), unless
   `compilePackages` names it.
2. An installed package with `perry.nativeLibrary`: its native library.
3. Another installed package: [its source is compiled](../packages/porting.md).
4. Otherwise the build stops.
