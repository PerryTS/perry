import net from "node:net";
import tls from "node:tls";
import { readFileSync } from "node:fs";

// A TLS server and its sockets are ordinary objects: they take properties, and
// `maxConnections` and a replaced `emit` have their effect.
const fixtures = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixtures));
const cert = readFileSync(new URL("localhost-cert.pem", fixtures));

function own(label: string, object: any) {
  const tag = Symbol("tag");
  object.custom = { label };
  object[tag] = 6;
  Object.defineProperty(object, "fixed", { value: 7, enumerable: true });
  Object.defineProperty(object, "self", { get() { return this; }, configurable: true });
  console.log(label, "getter", object.self === object);
  let set: any;
  Object.defineProperty(object, "both", {
    get: () => set,
    set(value) {
      set = [this === object, value];
    },
    configurable: true,
  });
  object.both = 9;
  console.log(label, "setter", object.both);
  let assigned = "assigned";
  try {
    object.fixed = 8;
  } catch (error) {
    assigned = (error as Error).name;
  }
  console.log(label, object.custom.label, object[tag], object.fixed, assigned);
  console.log(label, "custom" in object, Object.keys(object).includes("fixed"), delete object.custom, object.custom);
}

const server = tls.createServer({ key, cert });
own("server", server);
own("socket", new tls.TLSSocket(undefined as any));

console.log("limit", server.maxConnections);
server.maxConnections = 1;
console.log("limit", server.maxConnections);

const events: string[] = [];
const emit = server.emit;
server.emit = function (this: tls.Server, name: string, ...rest: any[]) {
  if (name === "listening" || name === "secureConnection" || name === "drop") events.push(name);
  return emit.apply(this, [name, ...rest] as any);
} as any;

let held: tls.TLSSocket | undefined;
let dropped = 0;
let port = 0;
server.on("secureConnection", (socket) => {
  own("accepted", socket);
  held = socket;
  socket.on("error", () => {});
  // The server is full now: this one is let go before any handshake.
  const second = net.connect(port, "127.0.0.1");
  second.on("error", () => {});
  second.on("close", () => {
    dropped++;
    settle();
  });
});
server.on("drop", (data: any) => {
  console.log("drop", Object.keys(data).join());
  console.log(data.localAddress, data.localPort === port, data.localFamily);
  console.log(data.remoteAddress, data.remotePort > 0, data.remoteFamily);
  dropped++;
  settle();
});
let first: tls.TLSSocket;
function settle() {
  if (dropped !== 2) return;
  server.getConnections((_error, count) => {
    console.log("connections", count);
    server.close(() => {
      console.log("events", events.join());
      console.log("closed", server.maxConnections, (server as any).fixed);
      (server as any).late = "yes";
      console.log("late", (server as any).late);
    });
    held!.end();
    first.end();
  });
}
server.listen(0, "127.0.0.1", () => {
  port = (server.address() as any).port;
  first = tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false });
  first.on("error", () => {});
  first.resume();
});
