# Bun Programs (`--platform bun`)

`--platform bun` compiles a program that was written for Bun:

```bash
perry compile app.ts --platform bun -o app
```

The program then has the global `Bun` object, with the APIs of Bun that Perry has.
Without the flag `typeof Bun` is `"undefined"`, as in Node, but imports from `"bun"`
and direct calls such as `Bun.file()` still work.

What to know:

- `Bun.version` is Perry's version, and `Bun.isStandaloneExecutable` is `true`.
- An API that Perry does not have is missing from `Bun`; calling it throws an error.
- `Bun.Terminal` works on macOS and Linux, not on Windows.
- A `Response` may have a body with status 204, 205 or 304, as in Bun. Node throws an
  error.
- Packages that have a separate `bun` entry in `exports` use it.

## Tail calls

As in Bun, `return f(x)` reuses the stack frame of its caller, so deep recursion of
this form does not overflow the stack. Consequences:

- The reused frames are missing from `Error.stack`.
- Endless recursion of this form runs forever instead of throwing a `RangeError`.

`--debug-symbols` keeps every frame. So do Android, HarmonyOS, Windows on ARM64 and
older Apple Watches. On the web and WASI the host must support `return_call`.

To compile files extracted from a Bun executable, see
[Files of a Bun program](embedding.md#files-of-a-bun-program).
