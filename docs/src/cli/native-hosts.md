# Native Host Programs

This page is for programs in C, C++ or Rust that contain compiled Perry code, such as
a browser or a game engine. For a library that other languages can call, a
[C library](../language/c-libraries.md) is simpler.

## Building a static library

```bash
perry compile app.ts --output-type staticlib -o libapp.a
```

The host calls `perry_module_init` to start the code. Two files appear beside the
archive:

| File | What the host does with it |
|---|---|
| `libapp.linkdeps.json` | Reads what to link: `archive`, every `link_archives[].path`, every entry of `link_args` and every entry of `link_objects` |
| `libapp.atom_image.o` | Links it as an object file, not inside an archive |

Add the libraries and frameworks that your `perry.nativeLibrary` packages need. With
`--no-link` the second file is called `_perry_atom_image.o`.

Compile against the runtime that the host links (`PERRY_RUNTIME_DIR`). Another runtime
also works, but uses more memory. To check, compile with `PERRY_SEED_IMAGE_VERIFY=1`
and start the program: it prints `atoms verified (…, image storage)` when it uses the
file in place, and `heap storage` when it had to copy it.

A host that unloads the library while it runs, for example a plugin that is closed with
`dlclose`, needs `--unloadable-image`. A `dylib` can always be unloaded.

## Several libraries in one host

`perry compile --help` does not show these flags. They are for hosts that compile
several libraries separately and run them in one process.

| Flag | What it does |
|---|---|
| `--host-surface <PATH>` | Manifest of a native provider that the host links itself (repeatable). |
| `--native-class-id-start <N>` | First class number this library may use. |
| `--native-class-id-limit <N>` | End of the class numbers this library may use; the number itself is not included. |
| `--native-class-id-receipt <PATH>` | Write the class numbers and file hashes of the build to this file. |
| `--native-browser-code-type script\|module` | Compile a library as a browser script or module. |
| `--native-dynamic-layouts` | Build a library that shares the object layouts of its host application. |
| `--native-layout-worker-rows <N>` | Layout rows the application keeps free for libraries built later (default: `0`). |
| `--native-layout-worker-families <N>` | How many of the rows kept free are for classes (default: `0`). |
| `--native-layout-bands <PATH>` | File in which the application records the rows it keeps free. |
| `--native-worker-image` | Build a Web Worker script that runs on several threads at once. |

Rules:

- The class numbers need both a start and a limit, and work for `staticlib` and `dylib`
  on 64-bit systems. Give each library its own range, and a new receipt path each time.
- At most one library, the application, may have its own object layouts. Build the others
  with `--native-dynamic-layouts`.
- `--native-layout-worker-rows` needs `--native-layout-bands`. Build the application
  first: it writes the file. The other libraries read it, so build them again whenever
  the application changes. A library that needs more rows than are free does not compile.
- `--native-worker-image` needs `--native-browser-code-type script` and
  `--native-dynamic-layouts`. Each thread gets its own copy of the script's variables.
