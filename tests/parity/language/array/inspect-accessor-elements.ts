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
// A caught throw leaves containers open: the reference still names the object
// that is, and a second visit to one it left is a back-edge. The line breaks
// after a throw are not part of it.
const flat = (value: unknown) => util.inspect(value, { getters: true, depth: 5 }).replace(/\s+/g, " ");
const failed = () => ({ v: 1, bad: { [util.inspect.custom]() { throw 1; } } });
{
  const left = failed();
  const outer: any = { get x() { return left; } };
  outer.self = outer;
  console.log(flat(outer));
  outer.left = left;
  console.log(flat(outer));
  console.log(flat({ get x() { return left; }, get y() { return left; } }));
  const list: any[] = [0, 1, 2];
  Object.defineProperty(list, 0, { get: () => ({ a: { b: left } }), enumerable: true });
  list[1] = list;
  console.log(flat(list));
  // A throw that leaves an object in which another was caught.
  const boom = { [util.inspect.custom]() { throw 2; } };
  const nested: any = { get x() { return { get y() { return failed(); }, boom }; } };
  nested.self = nested;
  console.log(flat(nested));
  const twice: any = { get x() { return { get y() { return left; }, z: left, boom }; } };
  twice.self = twice;
  twice.left = left;
  console.log(flat(twice));
}
// A hook gets the default `getters` as the program wrote it, and passes it on.
{
  const inner = { get only() { return 1; }, get both() { return 2; }, set both(v) {} };
  const hook = { [util.inspect.custom](depth: number, options: any, inspect: any) { return JSON.stringify(options.getters) + " " + inspect(inner, options); } };
  const defaults: any = util.inspect.defaultOptions, before = defaults.getters;
  for (const getters of ["get", "set", "other", true, false]) {
    defaults.getters = getters;
    console.log(getters, util.inspect(hook), util.inspect(hook, { getters: false }), util.inspect(hook, { getters: "get" } as any));
  }
  defaults.getters = before;
}
// The elements past a hole are those of the moment the hole is reached,
// whatever a getter after it does.
const changes: Record<string, (a: any[]) => void> = {
  hide: (a) => { Object.defineProperty(a, 4, { enumerable: false }); },
  show: (a) => { Object.defineProperty(a, 3, { enumerable: true }); },
  add: (a) => { a[5] = "new"; },
  hideBefore: (a) => { Object.defineProperty(a, 0, { enumerable: false }); },
  value: (a) => { a[4] = "changed"; },
};
for (const name in changes) {
  for (const first of [0, 2]) {
    const a: any[] = [0, , 2, 3, 4, ,];
    Object.defineProperty(a, 3, { enumerable: false, configurable: true });
    Object.defineProperty(a, first, { get() { changes[name](a); return "ran"; }, enumerable: true, configurable: true });
    console.log(name, first, util.inspect(a, { getters: true }));
  }
}
{
  const a: any[] = [0, , { [util.inspect.custom]() { a[4] = "new"; return "h"; } }, 3, , ,];
  console.log(a);
}
// `colors` styles the label, not the text of a throw.
{
  const list: any[] = [0, , 2], both: any[] = [0];
  Object.defineProperty(list, 0, { get() { return 5; }, enumerable: true });
  Object.defineProperty(list, 2, { get() { throw 3; }, enumerable: true });
  Object.defineProperty(both, 0, { get() { throw { a: 1 }; }, set(v) {}, enumerable: true });
  for (const getters of [true, false]) for (const value of [list, both]) console.log(JSON.stringify(util.inspect(value, { getters, colors: true })));
}
// Node drops the last container it entered, not the one that finished: after a
// caught throw a second visit to the object with the getter is a back-edge, and
// one to what the throw left is not.
{
  const c = { bad: { [util.inspect.custom]() { throw 1; } } }, left = { b: { c } };
  const outer = { get x() { return left; } }, closed = { fine: 1 };
  console.log(flat({ outer, again: outer, list: [outer, closed, closed] }));
  console.log(flat({ w: { outer, closed }, w2: { closed }, outer }));
  console.log(flat(new Map<any, any>([[outer, outer], ["set", new Set([outer])]])));
  const two = { get x() { return left; }, get y() { return left.b; }, z: { closed } };
  console.log(flat({ two, list: [two, two] }));
  const ring: any = { outer };
  ring.ring = ring;
  console.log(flat({ ring, again: ring, outer }));
  try {
    console.log(flat({ outer, left }));
  } catch (thrown) {
    console.log("threw", thrown);
  }
}
