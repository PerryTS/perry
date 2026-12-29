// A method call on a builtin object the runtime made, in a program that never
// names its constructor: asking whether the member's read can run a getter
// must not build the constructor's prototype, which this program has no
// layout for.
import { createHash } from "node:crypto";
import { statSync } from "node:fs";
import { getSystemErrorMap } from "node:util";

const attempt = (f: () => any): string => {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name}: ${e.message}`;
  }
};
const caught = (f: () => any): any => {
  try {
    return f();
  } catch (e) {
    return e;
  }
};
const byName = (o: any, name: string, ...args: any[]): any => o[name](...args);

// A Map: a typed receiver, `any`, spread, for-of, a computed name.
const typedMap = getSystemErrorMap();
const map: any = typedMap;
// libuv gives an error its own number on Windows, which has no errno.
const ENOENT = process.platform === "win32" ? -4058 : -2;
let total = 0;
for (const [name] of typedMap.values()) total += name.length;
for (const [name] of map.values()) total -= name.length;
for (const [code, [name]] of map) if (code === ENOENT) console.log("map for-of:", name);
console.log("map typed:", [...typedMap.values()].length === typedMap.size, typedMap.has(ENOENT));
console.log("map any:", [...map.values()].length === map.size, total, map.get(ENOENT)[0], map.has(1));
console.log("map iterators:", [...map.keys()].includes(ENOENT), [...map.entries()].length === map.size);
console.log("map by name:", byName(map, "has", ENOENT), [...byName(map, "values")].length === map.size);
let seen = 0;
map.forEach(() => seen++);
console.log("map forEach:", seen === map.size);
console.log("map next:", typeof map.values().next().value[0], map.keys().next().done);

// A Set.
const set: any = process.allowedNodeEnvironmentFlags;
console.log("set:", set.has("--no-such-flag"), [...set.values()].length === set.size, byName(set, "has", 1));

// Error cells thrown by the runtime.
const nothing: any = undefined;
for (const e of [caught(() => nothing.x), caught(() => (1.5).toFixed(1000)), caught(() => JSON.parse("{"))]) {
  console.log("error:", e.toString().split(":")[0], e.hasOwnProperty("message"), attempt(() => e.nope()));
}

// Bytes and their buffer.
const bytes: any = createHash("md5").update("x").digest();
console.log("bytes:", bytes.toString("hex"), [...bytes.values()].length, bytes.subarray(2).length, byName(bytes, "slice", 12).length);
console.log("array buffer:", typeof bytes.buffer.slice(0));

// Iterators and a generator object.
function* two(): any {
  yield 1;
  yield 2;
}
const iterators: any[] = [["a", "b"].entries(), "ab"[Symbol.iterator](), "a1b2".matchAll(/\d/g), two()];
for (const it of iterators) console.log("iterator:", JSON.stringify(it.next().value), [...it].length, it.hasOwnProperty("next"));

// An object, a function, primitives.
const plain: any = { k: 5, f(this: any, a: number) { return this.k + a; } };
console.log("object:", plain.f(1), byName(plain, "f", 2), attempt(() => plain.nope()));
console.log("function:", plain.f.call({ k: 1 }, 1), plain.f.bind({ k: 2 })(1), attempt(() => plain.f.nope()));
const values: any[] = ["abc", 12, true, Symbol.iterator];
console.log("primitives:", values.map((v) => v.toString()).join(" "), attempt(() => values[0].nope));

// A Date, then a promise.
const time: any = statSync(".").mtime;
console.log("date:", typeof time?.getTime());
const promise: any = (async () => 7)();
byName(promise, "then", (v: number) => console.log("promise:", v)).finally(() => console.log("finally"));
