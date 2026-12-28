# Running WASI Modules (`node:wasi`)

`node:wasi` runs a WebAssembly module written for WASI 0.1 (Preview 1), for
example a command compiled from C or Rust, inside a native Perry program. To turn
a Perry program itself into WASI, see [WASI](../platforms/wasi.md).

```ts,no-test
import { WASI } from "node:wasi";
import { readFileSync } from "node:fs";

const wasi = new WASI({
  version: "preview1",
  args: ["guest", "argument"],
  env: { MODE: "example" },
  preopens: { "/sandbox": "./guest-data" },
  returnOnExit: true,
});
const module = new WebAssembly.Module(readFileSync("guest.wasm"));
const instance = new WebAssembly.Instance(module, wasi.getImportObject());
console.log("exit status:", wasi.start(instance));
```

The program links Perry's WebAssembly engine when it uses `WebAssembly.*`. If it
only reaches the engine through a dependency, pass `--enable-wasm-runtime`.

## What the guest may do

- **Files:** only below the directories in `preopens`. Links that lead out are
  refused.
- **Environment and arguments:** only what you pass. Nothing is inherited.
- **Standard streams:** the program's own, unless you pass other descriptors.
  Perry gives the guest a copy, so a guest that closes one does not close yours.
  In Node it does.
- **Network:** none.

`start` runs a command and `initialize` prepares a library whose exports you call
later. Each `WASI` object has its own files and descriptors.

With `returnOnExit: true`, `start` returns the exit status of the guest. With
`false`, the guest's `proc_exit` ends your program too.

## Limits

- `version: "unstable"` (Preview 0) creates the object, but its modules do not run.
- A guest that reads or waits blocks the thread.
- There is no limit on the time or memory a guest uses.
  [`perry/component`](../native-libraries/components.md) has both.
- Error messages can differ from Node's.
- This works on Linux and macOS. It is not tested on Windows.
