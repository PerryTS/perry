# Bun Programs (`--platform bun`)

`--platform bun` compiles a program that was written for Bun:

```bash
perry compile app.ts --platform bun -o app
```

The program then has the global `Bun` object, with the APIs of Bun that Perry has.
Without the flag `typeof Bun` is `"undefined"`, as in Node, but imports from `"bun"`,
direct calls such as `Bun.file()` and `Bun` as a value (`const B = Bun`) still work.

What to know:

- `Bun.version` is Perry's version, and `Bun.isStandaloneExecutable` is `true`.
- An API that Perry does not have is missing from `Bun`; calling it throws an error.
- `Bun.Terminal` works on macOS and Linux, not on Windows.
- `import.meta.dir`, `import.meta.file` and `import.meta.path` are the folder, the
  file name and the full path of the module. They also exist without the flag, in
  every module of a program that imports or re-exports a value from `"bun"` or `"bun:*"`. In any
  other program, also one that only names `Bun`, they are `undefined`, as in Node.
- A `Response` may have a body with status 204, 205 or 304, as in Bun. Node throws an
  error.
- Packages that have a separate `bun` entry in `exports` use it.

## Plugins and `bun:jsc`

`plugin` from `"bun"` runs the `setup` function, so libraries that register a plugin start. The hooks
themselves (`onLoad`, `onResolve` and the others) are never called: a finished program does not
translate source files. Nor can it import a `.tsx` or `.jsx` file that was not compiled into it.

From `bun:jsc` only `heapStats()` exists. Its fields have the names of Bun and Perry's numbers;
`extraMemorySize` and `protectedGlobalObjectCount` are always 0. To compare two moments, call `gc(true)`
from `"bun"` before each.

## Tail calls

As in Bun, `return f(x)` reuses the stack frame of its caller, so deep recursion of
this form does not overflow the stack. Consequences:

- The reused frames are missing from `Error.stack`.
- Endless recursion of this form runs forever instead of throwing a `RangeError`.

`--debug-symbols` keeps every frame. So do Android, HarmonyOS, Windows on ARM64 and
older Apple Watches. On the web and WASI the host must support `return_call`.

To compile files extracted from a Bun executable, see
[Files of a Bun program](embedding.md#files-of-a-bun-program).
