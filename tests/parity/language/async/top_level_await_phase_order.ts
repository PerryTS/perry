// Ticks, promise jobs, timers, immediates, I/O completions and stream events
// come in the same order while the program waits in a top-level await as when
// the same code runs after the module's evaluation.
import * as fs from "node:fs";
import * as net from "node:net";
import { PassThrough } from "node:stream";

async function sequence(): Promise<string[]> {
  const log: string[] = [];
  const add = (text: string) => () => void log.push(text);
  const jobs = (from: string) => {
    process.nextTick(add(`${from} tick`));
    Promise.resolve().then(add(`${from} promise`));
    queueMicrotask(add(`${from} microtask`));
    setImmediate(add(`${from} immediate`));
  };

  // Two due timers, each with its own jobs.
  await new Promise<void>((resolve) => {
    setTimeout(() => (log.push("timer 1"), jobs("timer 1")), 1);
    setTimeout(() => (log.push("timer 2"), jobs("timer 2"), setImmediate(resolve)), 1);
    const end = Date.now() + 5;
    while (Date.now() < end);
  });

  // An I/O completion: its immediate runs before a timeout queued beside it.
  await new Promise<void>((resolve) => {
    fs.stat(".", () => {
      log.push("stat");
      jobs("stat");
      setTimeout(() => (log.push("stat timeout"), resolve()), 0);
      const end = Date.now() + 5;
      while (Date.now() < end);
    });
  });

  // Nested immediates take one turn each; a due timer runs between them.
  await new Promise<void>((resolve) => {
    setImmediate(() => {
      log.push("immediate 1");
      setTimeout(add("between"), 0);
      const end = Date.now() + 5;
      while (Date.now() < end);
      setImmediate(() => (log.push("immediate 2"), resolve()));
    });
  });

  // Streams, started in a timer callback.
  await new Promise<void>((resolve) => {
    setTimeout(() => {
      const through = new PassThrough();
      for (const name of ["end", "finish", "close"]) through.on(name, add(`through ${name}`));
      through.on("data", (chunk) => log.push(`through data ${chunk}`));
      through.on("close", () => setImmediate(resolve));
      through.write("a");
      through.end("b");
    }, 1);
  });

  // A socket, opened in a timer callback.
  await new Promise<void>((resolve) => {
    const server = net.createServer((socket) => socket.resume().end("bye"));
    server.listen(0, "127.0.0.1", () => {
      setTimeout(() => {
        const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
        log.push(`connecting ${socket.connecting}`);
        for (const name of ["connect", "ready", "end", "close"]) socket.on(name, add(`socket ${name}`));
        socket.on("connect", () => jobs("connect"));
        socket.on("data", (chunk) => log.push(`socket data ${chunk}`));
        socket.on("close", () => server.close(() => resolve()));
      }, 1);
    });
  });
  return log;
}

setTimeout(() => {
  console.log("HANG");
  process.exit(1);
}, 10_000).unref();
const first = await sequence();
console.log(first.join("\n"));
setTimeout(async () => {
  const second = await sequence();
  console.log("the same afterwards:", second.join("\n") === first.join("\n"));
}, 1);
