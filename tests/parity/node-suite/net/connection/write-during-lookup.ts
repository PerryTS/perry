// A socket whose `options.lookup` has not answered is connecting: writes and
// `end()` wait for the connection, as they do for a hostname the runtime
// resolves, and a destroy or a failed lookup fails their callbacks.
import * as net from "node:net";
import { Readable } from "node:stream";

let received = "";
const server = net.createServer({ allowHalfOpen: true }, (socket) => {
  let got = "";
  socket.setEncoding("utf8");
  socket.on("data", (data) => (got += data));
  socket.on("end", () => {
    received = got;
    socket.end("ack:" + got.length);
  });
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;

const failure = () => Object.assign(new Error("no such name"), { code: "ENOTFOUND" });
const one = (options: any) => (options.all ? [{ address: "127.0.0.1", family: 4 }] : "127.0.0.1");
const lookups: Record<string, any> = {
  later: (_host: string, options: any, callback: any) =>
    setTimeout(() => callback(null, one(options), 4), 5),
  now: (_host: string, options: any, callback: any) => callback(null, one(options), 4),
  // The server listens on IPv4 only, so the refused IPv6 answer falls back.
  race: (_host: string, _options: any, callback: any) =>
    setTimeout(
      () => callback(null, [{ address: "::1", family: 6 }, { address: "127.0.0.1", family: 4 }]),
      5,
    ),
  fails: (_host: string, _options: any, callback: any) => setTimeout(() => callback(failure()), 5),
  failsNow: (_host: string, _options: any, callback: any) => callback(failure()),
  // Node throws to the caller and leaves the socket connecting.
  empty: (_host: string, _options: any, callback: any) =>
    setTimeout(() => {
      try {
        callback(null, []);
      } catch (err: any) {
        console.log("empty threw", err.name);
      }
    }, 5),
  never: () => {},
};

type Log = (...args: any[]) => void;
function attempt(
  label: string,
  lookup: string,
  body: (socket: net.Socket, log: Log, done: (name: string) => (err?: any) => void) => void,
  options: any = {},
): Promise<void> {
  return new Promise((resolve) => {
    received = "";
    const failed: string[] = [];
    const log = (...args: any[]) => console.log(label, ...args);
    const socket = net.connect({
      port,
      host: "custom.test",
      lookup: lookups[lookup],
      ...options,
    });
    socket.on("connect", () => log("connect", socket.bytesWritten, socket.writableLength));
    socket.on("data", (data) => log("data", String(data)));
    socket.on("finish", () => log("finish"));
    socket.on("error", (err: any) => log("error", err.code));
    socket.on("close", (hadError) => {
      log("close", hadError, received.length > 40 ? received.length : received);
      setImmediate(() => {
        if (failed.length) log("failed", failed.join());
        resolve();
      });
    });
    // A failed write's callback may run before or after 'close'.
    body(socket, log, (name) => (err) => {
      if (err) failed.push(name);
      else log(name, "ok");
    });
    log("after", socket.connecting, socket.pending, socket.readyState, socket.destroyed);
  });
}

for (const [mode, lookup, options] of [
  ["all", "later", {}],
  ["family4", "later", { family: 4 }],
  ["sync", "now", {}],
  ["race", "race", {}],
] as const) {
  await attempt(mode + " write", lookup, (socket, log, done) => {
    log("returned", socket.write("hello", done("write")));
    log("queued", socket.bytesWritten, socket.writableLength, socket.bufferSize);
    socket.on("connect", () => socket.end());
  }, options);
  await attempt(mode + " writes", lookup, (socket, log) => {
    const order: string[] = [];
    socket.write("one,", () => order.push("1"));
    socket.write(Buffer.from("two,"), () => order.push("2"));
    socket.write("three", () => order.push("3"));
    socket.on("finish", () => log("callbacks", order.join()));
    socket.on("connect", () => socket.end());
  }, options);
  await attempt(mode + " cork", lookup, (socket, log, done) => {
    socket.cork();
    socket.write("a,", done("a"));
    socket.write("b", done("b"));
    log("corked", socket.writableCorked, socket.writableLength);
    socket.uncork();
    log("uncorked", socket.writableLength);
    socket.on("connect", () => socket.end());
  }, options);
  await attempt(mode + " full", lookup, (socket, log, done) => {
    log("returned", socket.write("x".repeat(70000), done("write")), socket.writableNeedDrain);
    socket.on("drain", () => socket.end());
  }, options);
  await attempt(mode + " unref", lookup, (socket, _log, done) => {
    socket.unref();
    socket.write("u", done("write"));
    socket.on("connect", () => {
      socket.ref();
      socket.end();
    });
  }, options);
  if (mode === "race") continue;
  await attempt(mode + " end", lookup, (socket, log, done) => {
    socket.write("by", done("write"));
    socket.end("e", done("end"));
    log("ended", socket.writableEnded, socket.writableLength);
  }, options);
}

await attempt("late", "later", (socket, log) => {
  setTimeout(() => log("returned", socket.write("late"), socket.writableLength), 0);
  socket.on("connect", () => socket.end());
});

await attempt("timeout", "later", (socket, log, done) => {
  socket.setTimeout(1, () => log("timeout"));
  socket.write("t", done("write"));
  socket.on("connect", () => {
    socket.setTimeout(0);
    socket.end();
  });
});

await attempt("pipe", "later", (socket) => {
  Readable.from([Buffer.from("p1"), Buffer.from("p2")]).pipe(socket);
});

// The socket is destroyed before the lookup answers.
await attempt("destroy", "never", (socket, log, done) => {
  socket.write("x", done("first"));
  socket.write("y", done("second"));
  socket.destroy();
  process.nextTick(() => log("tick"));
});
await attempt("destroy idle", "never", (socket, log) => {
  socket.destroy();
  setImmediate(() => log("immediate"));
});

// An empty answer leaves the write held until the socket is destroyed.
await attempt("empty", "empty", (socket, log, done) => {
  socket.write("x", done("write"));
  setTimeout(() => {
    log("still", socket.connecting, socket.pending, socket.writableLength);
    socket.destroy();
  }, 50);
});

// The lookup fails: each callback gets an error and the socket reports its own.
for (const lookup of ["fails", "failsNow"]) {
  await attempt(lookup, lookup, (socket, _log, done) => {
    socket.write("x", done("first"));
    socket.write("y", done("second"));
  });
}

server.close();
