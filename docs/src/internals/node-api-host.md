# Node-API host

How a compiled program runs a prebuilt `.node` addon: handles, finalizers, threads, loading and
shipping. Read this before you change `crates/perry-runtime/src/node_api_host/`. How a user turns it
on is in [Native addons](../packages/porting.md#native-addons).

The host implements the stable functions of Node-API up to version 10, without Node.js or another
JavaScript engine. It is linked only into a program that has an approved addon:
`js_runtime_install_node_api_host` is the only way to it, and the generated installer calls that
function only then. A package for which Perry has its own version keeps that version, even when it
is listed.

## Handles

An addon never sees a heap address. A `napi_value` is a slot number and a generation, packed into
one pointer word.

- The slots form a stack. Opening a scope records its height, and closing it goes back there. The
  live part is a set of GC roots, so a moving collection rewrites the slots.
- Every write takes a new generation. A handle that is used after its scope closed gives
  `napi_invalid_arg` and never another value.
- The initializer and every callback run in a scope of their own.
- `napi_escape_handle` works once for each scope.

> In the host's own code: put a value into a live slot before anything that can allocate or run
> JavaScript, and read it from the slot again afterwards.

There is one environment for each JavaScript thread. Two threads share neither an environment nor a
value.

**References.** With a count above zero, `napi_ref` roots its value. At zero, an object or symbol is
held weakly: a collection rewrites the reference when the target moves and clears it when the target
dies, and `napi_get_reference_value` then returns a null pointer. Other values stay strong at zero,
as in Node.js.

## Native data and finalizers

Wraps, externals, type tags and finalizers are native data in a cell that the object itself owns
(`metadata/owned.rs`). There is no table by address.

- When the cell dies, its finalizers go into a queue. They run later on the owning thread, outside
  the collection, in a scope, and may call JavaScript.
- `napi_remove_wrap` returns the pointer and prevents the finalizer. Deleting the reference that
  `napi_add_finalizer` returned can do the same.
- An external buffer or array buffer uses the same queue. Its bytes are not copied and do not move.
- Finalizers of one object run in the order in which they were added. Between objects there is no
  order.
- At the end of an environment, new work is refused, thread-safe functions and async work finish,
  cleanup hooks run in reverse order, and then the remaining finalizers run once. `process.exit()`
  skips this.

## Errors

No exception may cross the frames of an addon, in either direction.

- Every function that can throw catches the exception, stores it in the environment, and returns
  `napi_pending_exception`. Most functions then refuse to work until it is cleared.
- `napi_throw` only stores the error. When the callback returns, the host closes its scope and
  throws on Perry's side.
- An error in the completion of async work or in a finalizer has no caller, so it is an uncaught
  exception. In a callback of a thread-safe function this holds for modules of version 10; for older
  ones it is dropped with the warning `DEP0168`, as in Node.js.

## Several modules in one environment

Node.js gives each module its own environment. Perry has one, so each entry into an addon marks its
module as active: the initializer, callbacks, completions and finalizers. This is how
`node_api_get_module_file_name` and the rule above find the module. What stays shared:

- `napi_set_instance_data` belongs to the environment, not to the module;
- a cleanup hook gets no environment and counts for no module;
- JavaScript stays callable while the environment ends, so `napi_cannot_run_js` is never returned.

A module that declares no version, or one below 8, runs as version 8. Versions 9 and 10 run as
declared. A higher one, and an experimental one, is refused before its initializer runs.

## Threads

A foreign thread may only call `napi_call_threadsafe_function`, acquire or release such a function,
give up a reference, and call `napi_fatal_error`. Anything else returns `napi_invalid_arg` and
touches no JavaScript state.

- The `execute` half of async work runs on a worker, and its completion on the owning thread. Work
  can be cancelled only before it starts; the completion still runs, with `napi_cancelled`.
- A call of a thread-safe function copies a pointer into its queue and wakes the owner. A blocking
  call waits for room, but on the owner's own thread it returns `napi_would_deadlock`. After an
  abort, the remaining items are delivered with a null environment.
- A thread-safe function keeps the event loop alive until it is unreferenced.
- `napi_reference_unref` and `napi_delete_reference` from a foreign thread return `napi_ok`, and the
  owning thread carries them out at its next turn. The count they report is then 0, whatever the
  real one is.
- Each worker loads an addon for itself and runs its initializer. An addon that registers itself from
  a constructor (`napi_module_register`) does that once per process: the host keeps its descriptor,
  and the library stays loaded until the process ends.

## Functions that differ from Node.js

| Function | Here |
|---|---|
| `napi_run_script` | Always fails |
| `napi_get_uv_event_loop` | Always fails; there is no libuv |
| `napi_get_node_version` | Perry's version, with the release name `perry` |
| `node_api_create_external_string_*` | Copies the text, reports that, and runs the finalizer at once |
| `node_api_create_property_key_*` | An ordinary string |
| `napi_create_reference` | Accepts every type of value, for every module version |
| Experimental functions | Not exported |

`crates/perry-runtime-manifest/src/node_api_host_symbols.txt` lists the exported functions. The
linker's export list comes from the same file: only an addon build exports them, by name.

A program contains only the functions that its addons import. An addon that can reach any JavaScript
value, or that looks symbols up at run time with `dlsym`, gets all of them. Nearly every Windows library
imports `GetProcAddress`, so there Perry counts the names that it finds in the text of the addon instead.
The other names lead to a function that ends the program with a message.

## Loading an addon

`require()` and `process.dlopen()` share one loader. The list of addons is fixed at compile time,
and a `.node` file that is not in it is refused.

1. Find the entry in the manifest. If it is loaded already, return its exports.
2. Check the size and the SHA-256 of every file that belongs to the addon.
3. Load it with `dlopen` or `LoadLibraryExW`. Addons that import V8, NAN or `uv_*` symbols are
   refused with the name of the symbol.
4. Check the declared version.
5. Call `napi_register_module_v1`, or the initializer that a library registered with
   `napi_module_register` while it was loading.
6. Keep the exports as a root. If the initializer threw, the half-loaded module is dropped first.

The system opens the file again by its path after the check. So the check finds a damaged or
incomplete package, and does not protect against somebody who can write to the directory. Give the
directory the same permissions as the program.

For [WASI](../platforms/wasi.md#node-api-addons) the addon is linked into the program instead.

## The directory beside the program

```text
app
app.perry-native/
  manifest.json
  <hash of the package>/
    watcher.node
    ...
```

- The package's files keep their relative places, so `$ORIGIN` and `@loader_path` still work. Source
  files, documentation, build scripts and prebuilt files for other systems are left out.
  `perry.nativeAddonFiles` adds a file or folder by its exact path.
- A shared library that the addon loads from **another** package goes along, when the addon's own
  search path leads to it inside `node_modules`. This is how `sharp` finds `libvips`. Libraries of
  the system are not copied, and universal Mach-O files are not inspected.
- The program writes nothing at start, so a read-only directory is fine. Move the program and the
  directory together. In a macOS app it lies in `Contents/Frameworks`, and its files are signed
  before the app.
- When you build for another system, npm must have installed the package for that system. The
  compiler downloads nothing.

The manifest, the target, the file hashes and the exported names are part of the key of the build
cache. Absolute paths are not.

## Tests

`crates/perry/tests/node_api_host_e2e.rs` compiles a C addon and published packages, compares them
with Node.js, damages a sidecar on purpose, and limits what the host adds to a program. The parts
that need npm are skipped without network, unless `PERRY_REQUIRE_NPM_E2E=1` is set. A test of this
area must prove that the addon's own code ran.
