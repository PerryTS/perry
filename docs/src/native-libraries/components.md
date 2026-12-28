# WebAssembly Components (`perry/component`)

A component is a WebAssembly library with typed functions, described in a `.wit`
file. Any language can write one and any language can call it. Use `perry/component`
to run third-party plugins with limits on what they may touch, or to publish a
Perry library for other languages. It is experimental.

The engine is not in the release packages. Build it, and the tool that generates
the TypeScript bindings, from a checkout of the same Perry version:

```sh
cargo build --release -p perry-component-host -p perry-wit
```

A program that does not import `perry/component` does not link the engine.

| | Status |
| --- | --- |
| Call a component from a native Perry program | works; tested on Linux |
| Write a component in Perry, synchronous functions | works; tested on Linux |
| Write a component in Perry, `async` functions, futures or streams | not supported |
| Run a WASI 0.2 or 0.3.0 command | works; tested on Linux |
| Serve HTTP through a component | works, HTTP/1.1 only; tested on Linux |

## Call a component

Given this contract:

```wit
package perry:transform@1.0.0;

interface logging { log: func(message: string); }
interface transform { shout: func(text: string) -> result<string, string>; }

world plugin {
  import logging;
  export transform;
}
```

generate the bindings and load the component:

```sh
perry-wit world.wit generated plugin     # bindings.ts, guest.ts, world.json
```

```ts,no-test
import { readFileSync } from "node:fs";
import { load } from "./generated/bindings";

const plugin = load(readFileSync("plugin.wasm"), {
  "perry:transform/logging@1.0.0": { log: (message: string) => console.log(message) },
});
const answer = plugin.exports["perry:transform/transform@1.0.0"].shout("hello");
console.log(answer.tag === "ok" ? answer.value : `failed: ${answer.value}`);
plugin.dispose();
```

A WIT `result` comes back as a value. A crash of the component, or an exception in
one of your callbacks, is thrown and ends that component: load it again to go on.

| WIT | TypeScript |
| --- | --- |
| `s64`, `u64` | `bigint` |
| `list<u8>` | `Uint8Array` |
| `option`, `result`, `variant` | an object with `tag` and `value` |
| `resource` | a handle with `dispose()` |
| `async func` | a function that returns a `Promise` |
| `future<T>`, `stream<T>` | an object with `read()` and `dispose()` |

`error-context` and `stream<char>` are refused; use a byte stream for text. A
handle is not thenable, so `await future.read()`, not `await future`.

## Limits and rights

The third argument of `load` sets the limits of that one component. Without
`wasi`, it has no clock, files, network or environment at all.

```ts,no-test
const plugin = load(bytes, imports, {
  memoryBytes: 32 * 1024 * 1024,   // default 64 MiB
  fuel: 50_000_000,                // instructions per call, default 10 million
  wasi: {
    args: ["plugin"],
    env: { MODE: "preview" },
    inheritStdout: true,
    preopens: [{ hostPath: "./data", guestPath: "/data" }],   // read-only
    network: { tcp: true, dns: true, addresses: [{ address: "10.0.0.5", port: 443 }] },
  },
});
```

- `wasi: {}` gives clocks and random numbers only.
- A directory is read-only unless you set `readOnly: false`.
- A connection needs both the protocol (`tcp`, `udp`) and the address in
  `addresses`. `dns` allows looking a name up, not connecting to the answer.
- `fuel` counts instructions of the component. It does not bound time spent waiting
  for a file or a socket.

## Resources

A resource is an object that one side owns and the other holds by handle. Pass a
function instead of an object as the imports, and you get a factory for each
resource your program provides:

```ts,no-test
const plugin = load(bytes, (resources) => {
  const counter = resources["example:counters/api@1.0.0"].counter;
  return {
    "example:counters/api@1.0.0": {
      "[constructor]counter": (value: number) => counter.create({ value }),
      "[method]counter.read": (handle) => (counter.value(handle) as { value: number }).value,
    },
  };
});
```

- Passing an owned handle to a function that takes ownership ends your handle.
- A borrowed handle is valid until the call it came with returns.
- Call `dispose()`. A forgotten handle is released some time after the collector
  finds it, and not at all once the component has crashed.

## Futures and streams

`plugin.asyncTypes()` lists the future and stream types of the contract. `create()`
on one of them gives both ends:

```ts,no-test
const { value, writer } = await plugin.asyncTypes()[0].create();
```

Pass `value` to the component and write to `writer`. A write returns
`{ written, remaining, cancelled, closed }`; `remaining` holds what the component
did not take. One write at a time. Disposing the writer of a future before it is
written ends the component, because a future without a value cannot be closed.

## Run a command

`runComponentCommand` runs a whole WASI program once and returns its exit status. A
guest that exits does not end your program.

```ts,no-test
import { runComponentCommand } from "perry/component";

const status = runComponentCommand(bytes, { wasi: { args: ["tool", "--version"], inheritStdout: true } });
```

The call blocks until the program ends.

## Serve HTTP

A component that exports `wasi:http/incoming-handler` (0.2) or
`wasi:http/handler@0.3.0` answers requests of a server your program owns:

```ts,no-test
import { createComponentHttpServer, closeComponentHttpServer } from "perry/component";

const server = createComponentHttpServer({ address: "127.0.0.1:8080" });
try {
  await component.handleHttp(server);   // accepts and answers one request
} finally {
  closeComponentHttpServer(server);
}
```

Call it in a loop to serve more. A 0.3.0 handler can work on several requests at a
time; a 0.2 handler does one after the other. Each connection serves one request.
There is no HTTP/2, no upgrade and no CONNECT.

## Write a component in Perry

Register your functions with the generated `guest.ts`:

```ts,no-test
import { imports, register, type Exports } from "./generated/guest";

const exports: Exports = {
  "perry:transform/transform@1.0.0": {
    shout(text) {
      imports["perry:transform/logging@1.0.0"].log(text);
      return text === "" ? { tag: "err", value: "empty" } : { tag: "ok", value: text.toUpperCase() };
    },
  },
};
register(exports);
```

Perry has no single command for the rest. Generate the C adapter with
`perry-wit --guest-c world.wit generated plugin`, compile the program with
`--target wasi --output-type staticlib`, and link both with the WASI SDK.
`build_guest` in `tests/integration/wasi/component_acceptance/component_guest_acceptance.py` has the exact commands.

Promise jobs run after each exported call. Timers do not, because a library has no
event loop.

## See also

- [Component host](../internals/component-host.md): how the engine, the event loop
  and the collector work together.
- [WASI](../platforms/wasi.md): compile a whole program to WASI.
- [Plugins](../plugins/overview.md): native shared libraries, which run without a
  sandbox.
