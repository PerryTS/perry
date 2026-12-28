import crypto from "node:crypto";
import dns from "node:dns";
import { EventEmitter } from "node:events";
import fs from "node:fs";
import util from "node:util";
import zlib from "node:zlib";

// A Proxy around a function is a callback wherever a function is one, and is
// called through its apply trap.
const log: string[] = [];
const traced = (label: string, target: any = () => {}): any =>
  new Proxy(target, {
    apply(f, receiver, args) {
      log.push(`${label} ${args.length}`);
      return Reflect.apply(f, receiver, args);
    },
  });
const attempt = (label: string, f: (callback: any) => unknown) => {
  try {
    f(traced(label));
  } catch (e: any) {
    log.push(`${label} threw ${e.code}`);
  }
};
attempt("fs.stat", (c) => fs.stat("/", c));
attempt("fs.access", (c) => fs.access("/", c));
attempt("nextTick", (c) => process.nextTick(c, 1));
attempt("setTimeout", (c) => setTimeout(c, 1, 7));
attempt("setImmediate", (c) => setImmediate(c));
attempt("queueMicrotask", (c) => queueMicrotask(c));
attempt("randomBytes", (c) => crypto.randomBytes(4, c));
attempt("randomInt", (c) => crypto.randomInt(4, c));
attempt("pbkdf2", (c) => crypto.pbkdf2("a", "b", 1, 8, "sha1", c));
attempt("generatePrime", (c) => crypto.generatePrime(16, c));
attempt("dns.lookup", (c) => dns.lookup("127.0.0.1", c));
attempt("gzip", (c) => zlib.gzip("a", c));
attempt("callbackify", (c) => util.callbackify(async () => 1)(c));
attempt("emitter", (c) => {
  const emitter = new EventEmitter();
  emitter.on("x", c);
  emitter.once("x", c);
  emitter.emit("x", 1, 2);
});
util.promisify(traced("promisified", (value: number, done: any) => done(null, value + 1)))(1).then((v) =>
  log.push(`promisified gave ${v}`),
);
for (const [label, value] of [["object", {}], ["proxied object", new Proxy({}, {})], ["number", 5]] as any) {
  for (const [name, f] of [
    ["stat", () => fs.stat("/", value)],
    ["nextTick", () => process.nextTick(value)],
    ["on", () => new EventEmitter().on("x", value)],
  ] as any) {
    try {
      f();
      console.log(name, label, "accepted");
    } catch (e: any) {
      console.log(name, label, e.code);
    }
  }
}
setTimeout(() => console.log(log.sort().join("\n")), 500);
