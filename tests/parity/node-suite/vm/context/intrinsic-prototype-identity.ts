import * as vm from "node:vm";

// A context's intrinsics are read and written before the program's own.
const context: any = vm.createContext({});
const names = [
  "Object", "Array", "Function", "Boolean", "Number", "String", "Symbol", "BigInt",
  "Date", "RegExp", "Promise", "Map", "Set", "WeakMap", "WeakSet", "WeakRef",
  "FinalizationRegistry", "ArrayBuffer", "SharedArrayBuffer", "DataView",
  "Int8Array", "Uint8Array", "Uint8ClampedArray", "Int16Array", "Uint16Array",
  "Int32Array", "Uint32Array", "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array",
  "Error", "TypeError", "RangeError", "SyntaxError", "ReferenceError", "EvalError", "URIError",
  "AggregateError",
];
const foreign: any = {};
for (const name of names) {
  foreign[name] = vm.runInContext(name, context);
  foreign[name].prototype.fromContext = name;
}
const own: any = {
  Object: [{ a: 1 }, new Object()],
  Array: [[1], [], new Array(3), Array.from("ab"), [1, 2].map((x) => x), "a b".split(" ")],
  Function: [() => 1, function () {}, class {}, Math.max],
  Boolean: [true, Object(false)],
  Number: [1.5, Object(1)],
  String: ["a", Object("b")],
  Symbol: [Symbol("s")],
  BigInt: [1n],
  Date: [new Date(0)],
  RegExp: [/a/, new RegExp("b")],
  Promise: [Promise.resolve(1), (async () => 1)()],
  Map: [new Map([[1, 2]])],
  Set: [new Set([1])],
  WeakMap: [new WeakMap()],
  WeakSet: [new WeakSet()],
  WeakRef: [new WeakRef({})],
  FinalizationRegistry: [new FinalizationRegistry(() => {})],
  ArrayBuffer: [new ArrayBuffer(8)],
  SharedArrayBuffer: [new SharedArrayBuffer(8)],
  DataView: [new DataView(new ArrayBuffer(8))],
  Int8Array: [new Int8Array(1)],
  Uint8Array: [new Uint8Array(1), new TextEncoder().encode("a")],
  Uint8ClampedArray: [new Uint8ClampedArray(1)],
  Int16Array: [new Int16Array(1)],
  Uint16Array: [new Uint16Array(1)],
  Int32Array: [new Int32Array(1)],
  Uint32Array: [new Uint32Array(1)],
  Float32Array: [new Float32Array(1)],
  Float64Array: [new Float64Array(1)],
  BigInt64Array: [new BigInt64Array(1)],
  BigUint64Array: [new BigUint64Array(1)],
  Error: [new Error("a")],
  TypeError: [new TypeError("a")],
  RangeError: [new RangeError("a")],
  SyntaxError: [new SyntaxError("a")],
  ReferenceError: [new ReferenceError("a")],
  EvalError: [new EvalError("a")],
  URIError: [new URIError("a")],
  AggregateError: [new AggregateError([], "a")],
};
const read = (o: any, k: string) => o[k];
for (const name of names) {
  const ctor = (globalThis as any)[name];
  console.log(
    name,
    ctor === foreign[name],
    ctor.prototype === foreign[name].prototype,
    own[name].map((v: any) =>
      [
        read(v, "constructor") === ctor,
        Object.getPrototypeOf(v) === ctor.prototype,
        read(v, "fromContext"),
        v.fromContext,
      ].join("/"),
    ).join(" "),
  );
}

// The web classes of the program.
const webNames = ["URL", "URLSearchParams", "Event", "EventTarget", "AbortController", "Blob", "Headers"];
for (const name of webNames) {
  vm.runInContext(`typeof ${name} === "function" && (${name}.prototype.fromContext = 1)`, context);
}
const web: any = {
  URL: () => new URL("http://a/b"),
  URLSearchParams: () => new URLSearchParams("a=1"),
  Event: () => new Event("a"),
  EventTarget: () => new EventTarget(),
  AbortController: () => new AbortController(),
  Blob: () => new Blob([]),
  Headers: () => new Headers(),
};
for (const name of webNames) {
  const value = web[name]();
  const ctor = (globalThis as any)[name];
  console.log(name, read(value, "constructor") === ctor, Object.getPrototypeOf(value) === ctor.prototype, read(value, "fromContext"));
}
