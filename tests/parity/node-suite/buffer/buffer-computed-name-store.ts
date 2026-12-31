// `buf[name]` and `buf[name] = v` with a run-time name: own properties shadow
// `Buffer.prototype`, and everything a prototype, a descriptor or a locked
// Buffer decides still decides.
import { Buffer } from "node:buffer";

const get = (o: any, k: any) => o[k];
const put = (o: any, k: any, v: any) => {
  try {
    o[k] = v;
    return "ok";
  } catch (e: any) {
    return e.name;
  }
};
const kind = (v: any) => (typeof v === "function" ? "fn" : typeof v + " " + String(v));

// The measuring Buffer of a protocol encoder: each write method replaced.
const mock: any = Buffer.alloc(0);
const noop = function noop() {};
let replaced = 0;
for (const k in Buffer.prototype) {
  if (typeof get(mock, k) === "function") {
    put(mock, k, noop);
    replaced += get(mock, k) === noop ? 1 : 0;
  }
}
console.log("mock", replaced > 50, mock.writeInt8 === noop, mock.writeInt8(1, 2), Object.keys(mock).length === replaced);
console.log("others", Buffer.alloc(1).writeInt8 === noop, kind(get(Buffer.alloc(1), "writeInt8")));

const b: any = Buffer.from([1, 2, 3]);
console.log(put(b, "tag", "x"), get(b, "tag"), put(b, "tag", 7), get(b, "tag"), Object.keys(b).join());
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(b, "tag")), "tag" in b, b.hasOwnProperty("tag"));
put(b, "readUInt8", undefined);
console.log("own undefined", kind(get(b, "readUInt8")), "readUInt8" in b);
delete b.readUInt8;
console.log("deleted", kind(get(b, "readUInt8")), Object.keys(b).join());
put(b, "readUInt8", 5);
console.log("again", get(b, "readUInt8"), Object.keys(b).join());
delete b.tag;
console.log("gone", kind(get(b, "tag")), put(b, "tag", 9), Object.keys(b).join());

// Element names, and names that look like them.
for (const k of ["0", "1", "3", "-1", "-0", "1.5", "NaN", "Infinity", "-Infinity", "01", "1e3", "-x", "#p", ""]) {
  const c: any = Buffer.from([1, 2, 3]);
  console.log("name", JSON.stringify(k), kind(get(c, k)), put(c, k, 260), kind(get(c, k)), Object.keys(c).join());
}
for (const k of ["length", "byteLength", "byteOffset", "buffer", "parent", "offset", "constructor", "toString"]) {
  const c: any = Buffer.alloc(3);
  const r = put(c, k, 5);
  console.log("member", k, r, typeof get(c, k), Object.keys(c).join());
}
const symbol = Symbol("s");
console.log(put(b, symbol, 1), get(b, symbol));

// Own descriptors.
const d: any = Buffer.alloc(2);
let seen: any[] = [];
Object.defineProperty(d, "ro", { value: 1, writable: false, configurable: true });
Object.defineProperty(d, "acc", { get: () => "got", set: (v) => seen.push(v), configurable: true });
Object.defineProperty(d, "getter", { get: () => "only", configurable: true });
console.log(put(d, "ro", 2), get(d, "ro"), put(d, "acc", 3), get(d, "acc"), seen.join(), put(d, "getter", 4), get(d, "getter"));
console.log(put(d, "plain", 1), get(d, "plain"), get(d, "ro"), get(d, "acc"));
const late: any = Buffer.alloc(2);
put(late, "x", 1);
Object.defineProperty(late, "x", { writable: false });
console.log("late ro", put(late, "x", 2), get(late, "x"), put(late, "y", 3), get(late, "y"));
const turned: any = Buffer.from([7, 8]);
put(turned, "x", 1);
put(turned, "readUInt8", 2);
for (const k of ["x", "readUInt8"]) {
  Object.defineProperty(turned, k, {
    get(this: any) { return [this === turned, this.length, this[0]].join(); },
    set(this: any, v: any) { seen.push(`${k}${v}${this === turned}`); },
    configurable: true,
  });
}
console.log("turned", get(turned, "x"), get(turned, "readUInt8"), put(turned, "x", 3), get(turned, "x"), seen.join());

// Locked Buffers.
for (const lock of [Object.preventExtensions, Object.seal, Object.freeze] as any[]) {
  const c: any = Buffer.alloc(0);
  put(c, "had", 1);
  lock(c);
  console.log(lock.name, put(c, "had", 2), get(c, "had"), put(c, "more", 3), kind(get(c, "more")), kind(get(c, "readUInt8")));
}

// Views, a prototype of its own, a plain Uint8Array.
const view: any = Buffer.alloc(8).subarray(2, 4);
console.log("view", kind(get(view, "readUInt8")), put(view, "readUInt8", 1), get(view, "readUInt8"), put(view, "n", 2), Object.keys(view).join());
const other: any = Buffer.alloc(2);
Object.setPrototypeOf(other, { hello: "proto", set trap(v: any) { seen.push("trap" + v); } });
console.log("relinked", get(other, "hello"), kind(get(other, "readUInt8")), put(other, "trap", 1), put(other, "hello", 2), get(other, "hello"), seen.join());
const u8: any = new Uint8Array(2);
console.log("u8", kind(get(u8, "readUInt8")), put(u8, "readUInt8", 1), get(u8, "readUInt8"), kind(get(u8, "subarray")));

// Writes to the prototype chain show through, and its setters intercept.
const proto: any = Buffer.prototype;
const original = proto.readInt8;
const before: any = Buffer.alloc(1);
const withOwn: any = Buffer.alloc(1);
put(withOwn, "mine", 1);
proto.added = "added";
console.log("added", get(before, "added"), get(withOwn, "added"), put(before, "added", 2), get(before, "added"), proto.added);
const patched = function () {};
proto.readInt8 = patched;
console.log("patched", get(Buffer.alloc(1), "readInt8") === patched, get(withOwn, "readInt8") === patched);
proto.readInt8 = original;
Object.defineProperty(proto, "hook", { get() { return this.length; }, set(v) { seen.push("hook" + v + this.length); }, configurable: true });
Object.defineProperty(proto, "fixed", { value: 1, writable: false, configurable: true });
console.log("setter", put(before, "hook", 6), get(before, "hook"), Object.keys(before).join(), seen.join());
console.log("fixed", put(before, "fixed", 2), get(before, "fixed"), put(withOwn, "fixed", 2), get(withOwn, "fixed"));
delete proto.hook;
delete proto.fixed;
delete proto.added;
console.log("removed", kind(get(withOwn, "hook")), put(withOwn, "hook", 1), get(withOwn, "hook"), put(withOwn, "fixed", 2), get(withOwn, "fixed"));

// Many names, and values that the collector has to follow.
const many: any = Buffer.alloc(1);
for (let i = 0; i < 2000; i++) put(many, "k" + i, { i, pad: "p" + i });
let sum = 0;
for (let i = 0; i < 2000; i++) sum += get(many, "k" + i).i + get(many, "k" + i).pad.length;
console.log("many", sum, Object.keys(many).length, Object.keys(many).slice(0, 4).join());
