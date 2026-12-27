// The `signal` of a socket destroys it, as does `stream.addAbortSignal()`.
import * as net from "node:net";
import { addAbortSignal } from "node:stream";
import { once } from "node:events";

const server = net.createServer((socket) => {
  socket.on("error", () => {});
  socket.resume();
});
await once(server.listen(0, "127.0.0.1"), "listening");
const port = (server.address() as any).port;

const cases: [string, (signal: AbortSignal) => net.Socket][] = [
  ["connect({ signal })", (signal) => net.connect({ port, host: "127.0.0.1", signal } as any)],
  ["new Socket({ signal })", (signal) => new net.Socket({ signal } as any).connect(port, "127.0.0.1")],
  ["addAbortSignal", (signal) => addAbortSignal(signal, net.connect(port, "127.0.0.1"))],
];
for (const [name, open] of cases) {
  const controller = new AbortController();
  const socket = open(controller.signal);
  const log: string[] = [];
  socket.on("error", (error: any) => log.push(`${error.name} ${error.code} ${error.cause}`));
  await once(socket, "connect");
  const closed = new Promise((resolve) => socket.on("close", resolve));
  controller.abort("why");
  log.push(`destroyed ${socket.destroyed}`);
  console.log(name, log.join("; "), "close", await closed, log.join("; "));
}

const early = net.connect({ port, host: "127.0.0.1", signal: AbortSignal.abort() } as any);
console.log("aborted before", (await new Promise<any>((resolve) => early.on("error", resolve))).code);
early.destroy();
try {
  new net.Socket({ signal: {} } as any);
} catch (error: any) {
  console.log(error.name, error.code);
}

const finished = new AbortController();
const ended = net.connect({ port, host: "127.0.0.1", signal: finished.signal } as any);
ended.on("error", (error) => console.log("late error", error));
ended.end();
await once(ended, "close");
finished.abort();
console.log("abort after close", ended.destroyed);
server.close();
