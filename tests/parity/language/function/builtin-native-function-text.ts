// Function.prototype.toString of a built-in function is the NativeFunction
// text over its initial name (ECMA-262 20.2.3.5): constructors, methods,
// getters and setters ("get size"), symbol-keyed methods ("[Symbol.split]").
// A bound function has no name in its text.

const ctors: any[] = [
  Uint8Array, Float64Array, Map, Set, WeakMap, Array, Object, Function, ArrayBuffer,
  SharedArrayBuffer, DataView, Promise, RegExp, Date, Error, TypeError, Symbol, BigInt,
  Proxy, String, Number, Boolean,
];
for (const c of ctors) {
  console.log(String(c));
}

const methods: any[] = [
  Array.prototype.push, Array.prototype.map, Object.prototype.toString, Math.max,
  JSON.stringify, parseInt, String.prototype.slice, Map.prototype.get, Set.prototype.add,
  Uint8Array.from, Promise.resolve, Object.keys, Array.isArray,
  Array.prototype[Symbol.iterator], Map.prototype[Symbol.iterator],
  RegExp.prototype[Symbol.split], Symbol.prototype[Symbol.toPrimitive],
];
for (const m of methods) {
  console.log(`${m}`);
}

const accessors: any[] = [
  Object.getOwnPropertyDescriptor(Map.prototype, "size")!.get,
  Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength")!.get,
  Object.getOwnPropertyDescriptor(Object.prototype, "__proto__")!.set,
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag)!.get,
];
for (const a of accessors) {
  console.log(Function.prototype.toString.call(a));
}

// bound functions: anonymous text, whatever the target
console.log(String(Math.max.bind(null)), String(Map.bind(null)), String(function f() {}.bind(null)));

// a constructor read through a dynamic key and concatenated
const k: any = JSON.parse('"constructor"');
console.log(new Uint8Array(4)[k] + 1);
console.log(new Map()[k] + "", [][k] + "");

// node creates the console methods bound: anonymous text, own name kept
for (const m of ["log", "error", "warn", "info", "debug", "dir", "table", "time", "group", "assert"]) {
  const f: any = (console as any)[m];
  console.log(m, Function.prototype.toString.call(f), f.name);
}

// aliases share one function object: the text names the original
console.log(String(String.prototype.trimLeft), String(Set.prototype.keys));

// a redefined or deleted `name`. The spec keeps [[InitialName]] ("push" in
// node); perry follows the own `name` property until [[InitialName]] is
// recorded at birth, so the expected output (tests/parity/expected) has
// "renamed" and an anonymous text on these two rows.
const push: any = Array.prototype.push;
Object.defineProperty(push, "name", { value: "renamed" });
console.log("redefined", String(push), push.name);
const slice: any = String.prototype.slice;
delete slice.name;
console.log("deleted", String(slice), JSON.stringify(slice.name));
