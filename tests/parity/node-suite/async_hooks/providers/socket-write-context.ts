// A write the kernel does not take at once completes in the context of whoever
// wrote it, and so do 'drain' and what was written behind it. A server response
// hears of its writes through the same completions.
import * as http from "node:http";
import * as https from "node:https";
import * as net from "node:net";
import * as tls from "node:tls";
import { AsyncLocalStorage } from "node:async_hooks";
import { CERT, KEY } from "./fixtures/tls-credentials.js";

const storage = new AsyncLocalStorage<string>();
// Sorted: the order of an answer and of a write callback is not the subject.
let lines: string[] = [];
const log = (what: string) => lines.push(`${what} ${storage.getStore()}`);
const flush = () => {
  for (const line of lines.sort()) console.log(line);
  lines = [];
};
const credentials = { cert: CERT, key: KEY };

for (const secure of [false, true]) {
  console.log(secure ? "https" : "http");
  const handler: http.RequestListener = async (incoming, response) => {
    incoming.resume();
    storage.enterWith("handler");
    response.on("finish", () => log("response finish"));
    response.on("close", () => log("response close"));
    if (incoming.url === "/parts") {
      await new Promise<void>((resolve) =>
        storage.run("writer", () =>
          response.write("a", () => {
            log("response write");
            resolve();
          }),
        ),
      );
      await new Promise<void>((resolve) =>
        storage.run("big", () =>
          response.write(Buffer.alloc(4_000_000), () => {
            log("response big write");
            resolve();
          }),
        ),
      );
    }
    storage.run("ender", () => response.end("b", () => log("response end")));
  };
  const server = secure
    ? https.createServer(credentials, handler)
    : http.createServer(handler);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as net.AddressInfo;
  for (const path of ["/whole", "/parts"]) {
    console.log(path);
    await new Promise<void>((resolve) => {
      (secure ? https : http).get(
        { host: "127.0.0.1", port, path, agent: false, rejectUnauthorized: false },
        (response) => {
          response.resume();
          response.on("close", () => resolve());
        },
      );
    });
  }
  await new Promise<void>((resolve) => server.close(() => resolve()));
  flush();

  console.log(secure ? "tls" : "net");
  const sink = (socket: net.Socket) => {
    socket.resume();
    socket.on("end", () => socket.end());
  };
  const peer = secure ? tls.createServer(credentials, sink) : net.createServer(sink);
  await new Promise<void>((resolve) => peer.listen(0, "127.0.0.1", resolve));
  const address = peer.address() as net.AddressInfo;
  const socket = storage.run("socket", () => {
    const socket: net.Socket = secure
      ? tls.connect({ host: "127.0.0.1", port: address.port, rejectUnauthorized: false })
      : net.connect(address.port, "127.0.0.1");
    for (const event of ["drain", "finish", "end", "close"]) {
      socket.on(event, () => log(`socket ${event}`));
    }
    return socket;
  });
  const wrote = (name: string, data: string | Buffer) =>
    new Promise<void>((resolve) =>
      storage.run(name, () =>
        socket.write(data, () => {
          log(`socket ${name} write`);
          resolve();
        }),
      ),
    );
  await wrote("early", "a");
  await wrote("small", "b");
  await Promise.all([wrote("big", Buffer.alloc(8_000_000)), wrote("behind", "c")]);
  await wrote("after", "d");
  const done = new Promise((resolve) => socket.on("close", resolve));
  storage.run("ender", () => socket.end("e", () => log("socket end callback")));
  await done;
  await new Promise<void>((resolve) => peer.close(() => resolve()));
  flush();
}

// The end of the peer ends this side too, in the context of the socket.
const greeter = net.createServer((socket) => socket.end("bye"));
await new Promise<void>((resolve) => greeter.listen(0, "127.0.0.1", resolve));
const guest = storage.run("guest", () =>
  net.connect((greeter.address() as net.AddressInfo).port, "127.0.0.1"),
);
guest.resume();
guest.on("finish", () => log("guest finish"));
await new Promise((resolve) => guest.on("close", resolve));
greeter.close();
log("outside");
flush();
