// A concat argument that is not an array is one element, whatever object it is.
// This file must not mention isConcatSpreadable: a program that does takes another path.
const f = function (n: number) { return n };
const o = { k: () => 1 };
class C { }
const values: [string, any][] = [
  ["function", f], ["member", o.k], ["class", C], ["Map", new Map([[1, 2]])], ["Set", new Set([1])],
  ["WeakMap", new WeakMap()], ["Date", new Date(0)], ["RegExp", /x/], ["Error", new Error("e")],
  ["Promise", Promise.resolve(1)], ["Uint8Array", new Uint8Array(2)], ["Buffer", Buffer.from("ab")],
  ["ArrayBuffer", new ArrayBuffer(2)], ["DataView", new DataView(new ArrayBuffer(2))], ["symbol", Symbol("s")],
  ["bigint", 1n], ["object", { length: 2 }], ["generator", (function* () { yield 1 })()], ["URL", new URL("http://a.b/")],
  ["proxy", new Proxy({}, {})], ["bound", f.bind(null)], ["null", null], ["undefined", undefined], ["string", "ab"],
];
for (const [name, v] of values) {
  const one = [].concat(v);
  const mixed = ([0] as any[]).concat([1, 2], v, 3);
  console.log(name, one.length, one[0] === v, mixed.length, mixed[3] === v, mixed[4]);
}
// Written out, so that the argument's type is known at the call.
console.log(([] as any[]).concat(f, f).length, ([1] as any[]).concat(new Map()).length, [f].concat([f], f).map((g) => g(7)).join());
let handlers: any[] = [];
for (let i = 0; i < 3; i++) handlers = handlers.concat((x: number) => x + i);
console.log(handlers.map((h) => h(10)).join());
// An array, an array subclass and an array proxy are spread.
class Sub extends Array { }
console.log(([0] as any[]).concat(Sub.from([1, 2])).join(), ([0] as any[]).concat(new Proxy([1, 2], {})).join(), ([0] as any[]).concat([], [[1]]).length);
