import * as util from "node:util";
import * as assert from "node:assert";
// An array element with a getter or a setter: `util.inspect` prints its label,
// not the slot under the accessor. Deep equality calls the getter.
const forms: Record<string, () => PropertyDescriptor> = {
  getter: () => ({ get: () => "got", enumerable: true, configurable: true }),
  setter: () => ({ set() {}, enumerable: true, configurable: true }),
  both: () => ({ get: () => ({ deep: 1 }), set() {}, enumerable: true, configurable: true }),
  hidden: () => ({ get: () => 7, enumerable: false, configurable: true }),
  value: () => ({ value: "v", writable: false, enumerable: false, configurable: false }),
};
for (const f in forms) {
  const dense: any[] = [0, 1, "old", 3];
  Object.defineProperty(dense, 2, forms[f]());
  const hole: any[] = [0, , 2];
  Object.defineProperty(hole, 1, forms[f]());
  const last: any[] = [0];
  Object.defineProperty(last, 3, forms[f]());
  const far: any[] = [0];
  Object.defineProperty(far, 300000, forms[f]());
  far[300002] = "end";
  for (const [name, a] of Object.entries({ dense, hole, last, far })) {
    console.log(f, name, util.inspect(a));
    console.log(a);
    console.log(util.inspect({ it: a }, { getters: true, depth: 5 }), util.inspect(a, { showHidden: true }));
    console.log(util.format("%o %O %j", a.slice(0, 1), a, a.length));
  }
  console.log(util.inspect(new Error("e", { cause: dense })).includes("old"));
  console.log("equal", util.isDeepStrictEqual(dense, dense.slice()), util.isDeepStrictEqual(dense, [0, 1, "old", 3]), util.isDeepStrictEqual(dense.slice(), dense), util.isDeepStrictEqual(hole, [0, , 2]));
  try { assert.deepStrictEqual(dense, [0, 1, "got", 3]); console.log("same"); } catch (e: any) { console.log(e.code); }
}
// Past a hole, an element that is not enumerable counts as empty.
for (const [a, ...hidden] of [
  [[0, 1, , 3], 3], [[0, 1, , 3, 4], 3], [[0, 1, , 3, 4], 1], [[0, 1, , 3, 4], 1, 3], [[0, 1, 2, , 4, 5, 6, 7], 0, 2, 5],
  [[0, 1, , 3, 4, 5, , 7], 4, 7], [[, 1, 2], 1], [[0, 1, 2], 1],
] as [any[], ...number[]][]) {
  for (const i of hidden) Object.defineProperty(a, i, { enumerable: false });
  console.log(a, util.inspect(a, { showHidden: true }));
}
// The elements shown are those at the first hole: a getter that hides or shows one later changes none.
for (const [enumerable, inner] of [[false, true], [true, false]]) {
  const a: any[] = [, 1, 2, 3];
  Object.defineProperty(a, 2, { enumerable: inner });
  Object.defineProperty(a, 1, { get() { Object.defineProperty(a, 2, { enumerable }); return 1; }, enumerable: true });
  console.log(util.inspect(a, { getters: true }));
}
// The label takes no part in the numeric columns.
const numbers = Array.from({ length: 30 }, (_, i) => i * 100);
console.log(numbers);
Object.defineProperty(numbers, 4, { get: () => "one", enumerable: true });
console.log(numbers);
// A getter that shortens the array it is on, under `getters`.
const shrink: any[] = [1, 2, 3, 4, 5];
Object.defineProperty(shrink, 1, { get() { shrink.length = 3; return "cut"; }, enumerable: true });
console.log(util.inspect(shrink, { getters: true }), shrink.length);
// What a getter throws is part of the text, on an array and on an object.
const thrown: Record<string, () => any> = {
  text: () => { throw "text"; },
  number: () => { throw 5; },
  nothing: () => { throw undefined; },
  nil: () => { throw null; },
  symbol: () => { throw Symbol("s"); },
  object: () => { throw { message: "m" }; },
  nested: () => { throw { get message() { throw 1; } }; },
};
for (const name in thrown) {
  const list: any[] = [1, 2, 3];
  Object.defineProperty(list, 1, { get: thrown[name], enumerable: true });
  const object = Object.defineProperty({}, "x", { get: thrown[name], set() {}, enumerable: true });
  console.log(name, util.inspect(list), util.inspect(list, { getters: true }), util.inspect(object, { getters: true }));
}
const failing = { get x() { throw new TypeError("boom"); }, get y() { return { [util.inspect.custom]() { throw new Error("hook"); } }; }, z: { deep: { er: { est: 1 } } } };
const text = util.inspect(failing, { getters: true });
console.log(text.includes("x: [Getter: <Inspection threw (TypeError: boom"), text.includes("y: [Getter: <Inspection threw (Error: hook"), text.includes("[Object]"));
// The options of the inspection hold after a throw inside it.
console.log(util.inspect({ get a() { throw 1; }, get b() { return 2; }, c: { d: { e: 1 } } }, { getters: true, depth: 0 }));
console.log(util.inspect({ get a() { return 1; } }));
// `getters` is true, "get" or "set"; any other value runs no getter.
const pair: any[] = [0, 1, 2];
Object.defineProperty(pair, 0, { get: () => "g", enumerable: true });
Object.defineProperty(pair, 1, { get: () => "gs", set() {}, enumerable: true });
const both = { get g() { return "g"; }, get gs() { return { v: 1 }; }, set gs(v: any) {}, set s(v: any) {} };
for (const getters of [true, false, "get", "set", "other", "", 1, 0, null, undefined, {}] as any[]) {
  console.log(getters, util.inspect(pair, { getters }), util.inspect(both, { getters }), util.formatWithOptions({ getters }, "%O", both));
  console.dir(both, { getters });
}
console.log(util.inspect({ [util.inspect.custom](depth: number, options: any) { return "hook " + options.getters; } }, { getters: "set" } as any));
