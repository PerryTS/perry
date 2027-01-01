import http2 from "node:http2";
import net from "node:net";
import tls from "node:tls";
import { Duplex } from "node:stream";
import { EventEmitter } from "node:events";
import { readFileSync } from "node:fs";

// Servers, sessions and streams are objects: a program reads their classes,
// gives them members and replaces their methods as it does with any other.
const fixture = (name: string) => readFileSync(new URL(`../../tls/fixtures/${name}`, import.meta.url));
const chain = (value: any) => {
  const names: string[] = [];
  for (let at = Object.getPrototypeOf(value); at; at = Object.getPrototypeOf(at)) names.push(at.constructor.name);
  return names.join(" > ");
};
const attempt = (what: () => unknown) => {
  try {
    return String(what());
  } catch (error: any) {
    return `${error.name} ${error.code}`;
  }
};
const classes: any = { EventEmitter, Duplex, NetServer: net.Server, NetSocket: net.Socket, TlsServer: tls.Server };
function show(who: string, value: any) {
  console.log(who, "|", value.constructor.name, "|", chain(value), "|", Object.prototype.toString.call(value), String(value), typeof value);
  console.log(who, "instanceof", Object.keys(classes).filter((name) => value instanceof classes[name]).join());
  console.log(who, "clone", attempt(() => structuredClone(value)));
  console.log(who, "json", attempt(() => JSON.stringify(value).length > 1));
  const proto = Object.getPrototypeOf(value);
  value.extra = { a: 1 };
  console.log(who, "extra", value.extra.a, Object.keys(value).includes("extra"), "extra" in value, Object.hasOwn(value, "extra"), delete value.extra, value.extra);
  const sym = Symbol("s");
  value[sym] = 3;
  console.log(who, "symbol", value[sym], Object.getOwnPropertySymbols(value).includes(sym));
  Object.defineProperty(value, "fixed", { value: 5 });
  console.log(who, "fixed", value.fixed, attempt(() => { "use strict"; value.fixed = 6; }), Object.isExtensible(value));
  proto.addedByProgram = function () { return this === value; };
  console.log(who, "added", value.addedByProgram(), "addedByProgram" in value, Object.hasOwn(value, "addedByProgram"));
  delete proto.addedByProgram;
  console.log(who, "on", value.on === EventEmitter.prototype.on, Object.hasOwn(value, "on"), typeof value.nothing, "nothing" in value);
  const weak = new WeakMap([[value, 1]]);
  console.log(who, "key", weak.get(value), new Set([value, value]).size, value === value, Object.is(value, value));
  let seen = 0;
  const first = () => seen++;
  value.on("mine", first).once("mine", first).prependListener("mine", first);
  console.log(who, "events", value.listenerCount("mine"), value.emit("mine"), value.emit("mine"), seen, value.eventNames().includes("mine"), value.rawListeners("mine").length);
  value.removeAllListeners("mine");
  value.setMaxListeners(20);
  console.log(who, "max", value.getMaxListeners());
}
function replaced(who: string, value: any, name: string, call: () => unknown) {
  const proto = Object.getPrototypeOf(value);
  const original = value[name];
  console.log(who, name, typeof original, original.name, original.length);
  value[name] = function () { return `own ${this === value}`; };
  console.log(who, name, call());
  delete value[name];
  let owner = proto;
  while (owner && !Object.hasOwn(owner, name)) owner = Object.getPrototypeOf(owner);
  const descriptor = Object.getOwnPropertyDescriptor(owner, name)!;
  console.log(who, name, owner.constructor.name, descriptor.writable, descriptor.enumerable, descriptor.configurable);
  owner[name] = function (...args: any[]) { return `proto ${this === value}`; };
  console.log(who, name, call());
  Object.defineProperty(owner, name, descriptor);
  console.log(who, name, value[name] === original);
}

const plain: any = http2.createServer();
const secure: any = http2.createSecureServer({ key: fixture("localhost-key.pem"), cert: fixture("localhost-cert.pem") });
show("server", plain);
show("secure server", secure);
console.log(Object.keys(plain).join());
replaced("server", plain, "setTimeout", () => plain.setTimeout(5));
replaced("server", plain, "close", () => plain.close());
secure.close(() => {});

plain.on("stream", (stream: any) => {
  show("server stream", stream);
  show("server session", stream.session);
  console.log(stream.session === stream.session, stream.session.constructor !== Duplex);
  replaced("server stream", stream, "respond", () => stream.respond({}));
  replaced("server stream", stream, "priority", () => stream.priority({}));
  replaced("server session", stream.session, "ping", () => stream.session.ping());
  stream.respond();
  stream.end("body");
});
plain.listen(0, "127.0.0.1", () => {
  const client: any = http2.connect(`http://127.0.0.1:${plain.address().port}`);
  show("client session", client);
  console.log(Object.keys(client).join());
  replaced("client session", client, "request", () => client.request());
  const stream: any = client.request({ ":path": "/" });
  show("client stream", stream);
  console.log(Object.getPrototypeOf(Object.getPrototypeOf(stream)) !== Object.getPrototypeOf(stream));
  stream.setEncoding("utf8");
  stream.on("data", (text: string) => console.log(text));
  stream.on("end", () => {
    client.close();
    plain.close(() => console.log("closed", client.destroyed, stream.destroyed));
  });
});
