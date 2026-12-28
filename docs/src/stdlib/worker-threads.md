# Workers (`node:worker_threads`)

This page is for programs that already use the workers of Node.js or of the web. New code is
shorter with [`perry/thread`](../threading/overview.md).

```typescript,no-test
// main.ts
import { Worker } from "node:worker_threads";

const worker = new Worker(new URL("./worker.ts", import.meta.url), { workerData: { value: 21 } });
worker.on("message", (message) => console.log(message.result));   // 42

// worker.ts
import { parentPort, workerData } from "node:worker_threads";

parentPort!.postMessage({ result: workerData.value * 2 });
```

The global `Worker` of browsers and Bun works in the same way, with `onmessage` and `postMessage`.
So do `MessageChannel`, `BroadcastChannel`, `SharedArrayBuffer` with `Atomics`, and the transfer of
buffers and ports.

## The file of the worker {#worker-files}

Perry compiles the file of each worker into the program, so **it must be able to find the file while
it compiles**:

- `new URL("./worker.ts", import.meta.url)`, or a fixed path;
- the result of a small function of the same file that returns such an address, if it always leads
  to one file.

With any other name, `new Worker` throws an error when the program reaches it. With
`const { Worker } = require("node:worker_threads")` only fixed paths are found. A worker made from a
text (`eval: true`) needs a text that is fixed in the source.

## Environment variables

A worker gets a copy of the environment, taken when it starts. `env: { … }` gives it another one,
and `env: SHARE_ENV` shares yours.

## What a worker cannot do

As in Node.js, `process.chdir()`, `process.abort()`, setting `process.umask()` and changing the user
fail inside a worker, and `process.exit()` ends only the worker.

## Differences from Node.js

- `moveMessagePortToContext` does not work.
- A listener for a `MessagePort` must be a function. An object with `handleEvent` is not called.
- A named import of `title` from `node:process` does not follow later changes inside a worker; read
  `process.title`.
