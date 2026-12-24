import * as tls from "node:tls";
import { readFileSync } from "node:fs";

const key = readFileSync(new URL("./fixtures/localhost-key.pem", import.meta.url));
const cert = readFileSync(new URL("./fixtures/localhost-cert.pem", import.meta.url));

// The conditional receiver reaches handle dispatch with an inline "error".
const server = key.length ? tls.createServer({ key, cert }, () => {}) : null;
if (!server) throw new Error("empty fixture");
await new Promise<void>((resolve, reject) => {
  server.once("error", reject);
  server.on("close", () => console.log("close"));
  server.listen(0, "127.0.0.1", resolve);
});

function exercise(target: any, name: string | symbol) {
  const calls: string[] = [];
  const first = (v: string) => calls.push("first-" + v);
  const same = (v: string) => calls.push("same-" + v);
  const removed = () => calls.push("removed");
  target.on(name, same);
  target.once(name, same);
  target.prependListener(name, first);
  target.addListener(name, removed);
  target.off(name, removed);
  console.log(target.listenerCount(name), target.eventNames().includes(name));
  console.log(target.emit(name, "A"), target.emit(name, "B"), calls.join(","));
  target.removeListener(name, first);
  target.off(name, same);
  console.log(target.listenerCount(name), target.emit(name, "C"));
}

function check(target: any) {
  const a = Symbol("short");
  const b = Symbol("short");
  target.on(a, () => console.log("wrong symbol"));
  exercise(target, "short");
  exercise(target, "longer event");
  exercise(target, b);
  console.log(target.listenerCount(a), target.listenerCount(b));
  target.removeAllListeners(a);
  console.log(target.emit(a));
  target.once(42, () => console.log("number"));
  console.log(target.emit("42"));
}

check(server);
const socket = new tls.TLSSocket();
check(socket);
socket.destroy();

// A statically known Server also has native event entry points.
const direct = tls.createServer();
const event = Symbol("direct");
direct.once(event, () => console.log("direct"));
console.log(direct.eventNames().includes(event), direct.listenerCount(event));
console.log(direct.emit(event), direct.emit(event));
await new Promise<void>((resolve) => server.close(() => resolve()));
