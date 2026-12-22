import * as util from "node:util";
import assert from "node:assert";
import * as crypto from "node:crypto";

// Each pair is compared by every deep comparison, in both directions.
const pairs: [string, any, any][] = [];
const add = (name: string, a: any, b: any) => pairs.push([name, a, b]);
const nest = (depth: number, leaf: any): any => (depth ? { d: nest(depth - 1, leaf) } : leaf);
const obj = (props: any, extra: any = {}) => Object.assign(Object.create(null), props, extra);

// Primitives
add("numbers", 1, 1);
add("zeros", 0, -0);
add("nested zeros", { z: 0 }, { z: -0 });
add("NaN", NaN, NaN);
add("nested NaN", [NaN], [NaN]);
add("number and string", 1, "1");
add("nested number and string", { a: 1 }, { a: "1" });
add("null and undefined", null, undefined);
add("nested null and undefined", { a: null }, { a: undefined });
add("bigint and number", [1n], [1]);
add("bigints", [10n ** 30n], [10n ** 30n]);
add("true and 1", [true], [1]);
add("null and object", null, {});
add("strings", "a long enough string", "a long enough " + "string");
add("symbols", Symbol("s"), Symbol("s"));

// Functions
add("functions with one source", () => 1, () => 1);
add("nested functions", { f: () => 1 }, { f: () => 1 });
const shared = () => 2;
add("one function", { f: shared }, { f: shared });
class Twin1 {}
class Twin2 {}
add("two classes", Twin1, Twin2);
add("instances of two classes", new Twin1(), new Twin2());
add("instances of one class", new Twin1(), new Twin1());
add("instance and literal", new Twin1(), {});

// Objects
add("key order", { a: 1, b: 2 }, { b: 2, a: 1 });
add("missing key", { a: 1, b: undefined }, { a: 1, c: undefined });
add("extra key", { a: 1 }, { a: 1, b: undefined });
add("getter and data property", { get a() { return 1; } }, { a: 1 });
add("getters that differ", { get a() { return 1; } }, { get a() { return 2; } });
add("null prototype", obj({ a: 1 }), { a: 1 });
add("null prototypes", obj({ a: 1 }), obj({ a: 1 }));
add("own constructor", { constructor: Object, a: 1 }, { constructor: Object, a: 1 });
add("own constructors differ", { constructor: 1 }, { constructor: 2 });
add("setPrototypeOf", Object.setPrototypeOf({}, Twin1.prototype), new Twin1());
add("created from an object", Object.create({ x: 1 }), Object.create({ x: 1 }));
add("hidden property", Object.defineProperty({ a: 1 }, "h", { value: 1 }), { a: 1 });
add("hidden and visible", Object.defineProperty({}, "h", { value: 1 }), { h: 1 });
const sym = Symbol("key");
add("symbol keys", { [sym]: 1 }, { [sym]: 1 });
add("symbol values", { [sym]: 1 }, { [sym]: 2 });
add("symbol missing", { [sym]: 1 }, {});
add("hidden symbol", Object.defineProperty({}, sym, { value: 1 }), {});
add("index keys", { 1: "a", 0: "b", x: 1 }, { x: 1, 0: "b", 1: "a" });
add("inspect hook", { [util.inspect.custom]: shared, a: 1 }, { [util.inspect.custom]: shared, a: 2 });
add("toStringTag", { [Symbol.toStringTag]: "A" }, { [Symbol.toStringTag]: "B" });
class Private { #v; constructor(v: number) { this.#v = v; } get() { return this.#v; } }
add("private fields", new Private(1), new Private(2));
class Tagged { get [Symbol.toStringTag]() { return "T"; } }
add("tagged class", new Tagged(), new Tagged());
add("many keys", Object.fromEntries(Array.from({ length: 200 }, (_, i) => ["k" + i, i])), Object.fromEntries(Array.from({ length: 200 }, (_, i) => ["k" + i, i === 199 ? 0 : i])));
for (const depth of [3, 12, 40]) add("depth " + depth, nest(depth, 1), nest(depth, 2));
add("equal at depth 40", nest(40, [1]), nest(40, [1]));

// Proxies
add("proxy and target", new Proxy({ a: 1 }, {}), { a: 1 });
add("proxies that differ", new Proxy({ a: 1 }, {}), new Proxy({ a: 2 }, {}));
add("proxied array", new Proxy([1, 2], {}), [1, 2]);

// Arrays
add("arrays", [1, "a", { b: [2] }], [1, "a", { b: [2] }]);
add("array lengths", [1, 2], [1, 2, 3]);
add("array subset", [1, 2, 3], [1, 3]);
add("array and object", [], {});
add("array-like", { 0: 1, length: 1 }, [1]);
add("hole and undefined", [, 1], [undefined, 1]);
add("holes", [, 1, , 2], [, 1, , 2]);
add("holes elsewhere", [, 1, 2], [1, , 2]);
add("undefined elements", [undefined, 1], [undefined, 1]);
add("null element", [null], [undefined]);
add("null and value", [null], [5]);
add("named properties", Object.assign([1], { n: 1 }), Object.assign([1], { n: 1 }));
add("named properties differ", Object.assign([1], { n: 1 }), Object.assign([1], { n: 2 }));
add("named property missing", Object.assign([1], { n: 1 }), [1]);
add("array symbol key", Object.assign([1], { [sym]: 1 }), [1]);
add("long arrays", Array.from({ length: 300 }, (_, i) => i), Array.from({ length: 300 }, (_, i) => (i === 299 ? 0 : i)));
class List extends Array {}
add("array subclass", List.from([1, 2]), [1, 2]);
add("array subclasses", List.from([1, 2]), List.from([1, 2]));
add("array subclasses differ", List.from([1, 2]), List.from([1, 3]));
add("accessor element", Object.defineProperty([1, 2], 0, { get: () => 1, enumerable: true }), [1, 2]);
const args = (...xs: any[]) => (function () { return arguments; } as any)(...xs);
add("arguments", args(1, 2), args(1, 2));
add("arguments differ", args(1, 2), args(1, 3));
add("arguments and array", args(1), [1]);

// Sets
add("sets", new Set([1, 2]), new Set([2, 1]));
add("sets differ", new Set([1, 2]), new Set([1, 3]));
add("set and strings", new Set([1, 2, 3]), new Set(["1", "2", 3]));
add("sets of null", new Set([null, 1, 2]), new Set([undefined, 1, 2]));
add("sets of objects", new Set([{ a: 1 }, { b: 2 }, { c: 3 }]), new Set([{ c: 3 }, { a: 1 }, { b: 2 }]));
add("sets of objects differ", new Set([{ a: 1 }, { b: 2 }, { c: 3 }]), new Set([{ c: 3 }, { a: 1 }, { b: 3 }]));
add("sets with repeats", new Set([{ a: 1 }, { a: 1 }, { b: 1 }]), new Set([{ a: 1 }, { b: 1 }, { b: 1 }]));
add("small sets", new Set([[1], [2]]), new Set([[2], [1]]));
add("set subset", new Set([1, [2], [3]]), new Set([[3]]));
add("nested set order", { s: new Set([[1], [2]]) }, { s: new Set([[2], [1]]) });
add("sets of sets", new Set([new Set([1, 2]), new Set([3])]), new Set([new Set([3]), new Set([2, 1])]));
add("set properties", Object.assign(new Set([1]), { n: 1 }), new Set([1]));
class Bag extends Set {}
add("set subclass", new Bag([1]), new Set([1]));
add("set subclasses", new Bag([1, [2]]), new Bag([1, [2]]));
add("set subclasses differ", new Bag([1]), new Bag([2]));

// Maps
add("maps", new Map<any, any>([["a", 1], ["b", [2]]]), new Map<any, any>([["b", [2]], ["a", 1]]));
add("map values", new Map([["a", 1]]), new Map([["a", 2]]));
add("map loose values", new Map([["a", 1]]), new Map([["a", "1"]]));
add("map loose keys", new Map<any, any>([[1, "x"], [2, "y"]]), new Map<any, any>([["1", "x"], ["2", "y"]]));
add("map null key", new Map([[null, 1]]), new Map([[undefined, 1]]));
add("map undefined value", new Map([["a", undefined]]), new Map([["b", undefined]]));
add("map object keys", new Map([[{ a: 1 }, 1], [{ b: 1 }, 2]]), new Map([[{ b: 1 }, 2], [{ a: 1 }, 1]]));
add("map object keys swapped", new Map([[{ a: 1 }, 1], [{ b: 1 }, 2]]), new Map([[{ b: 1 }, 1], [{ a: 1 }, 2]]));
add("map mixed keys", new Map<any, any>([[{ a: 1 }, 1], ["k", 2], [[1], 3]]), new Map<any, any>([[[1], 3], [{ a: 1 }, 1], ["k", 2]]));
add("map subset", new Map<any, any>([[{ a: 1 }, 1], ["k", 2]]), new Map<any, any>([[{ a: 1 }, 1]]));
add("map and set", new Map(), new Set());
class Table extends Map {}
add("map subclasses", new Table([["a", 1]]), new Table([["a", 1]]));
add("map subclasses differ", new Table([["a", 1]]), new Table([["a", 2]]));

// Built-in values
add("dates", new Date(5), new Date(5));
add("dates differ", new Date(5), new Date(6));
add("invalid dates", new Date(NaN), new Date(NaN));
add("date properties", Object.assign(new Date(5), { n: 1 }), new Date(5));
add("date and object", new Date(5), {});
add("regexps", /a/g, /a/g);
add("regexp flags", /a/g, /a/i);
add("regexp source", /a/, /b/);
add("regexp lastIndex", Object.assign(/a/g, { lastIndex: 1 }), /a/g);
for (const [name, a, b] of [["numbers", 1, 1], ["numbers differ", 1, 2], ["zeros", 0, -0], ["strings", "a", "a"], ["strings differ", "a", "b"], ["booleans", true, false], ["bigints", 1n, 1n], ["bigints differ", 1n, 2n], ["kinds", 1, "1"]] as any) add("boxed " + name, Object(a), Object(b));
add("boxed and primitive", Object(1), 1);
add("boxed symbols", Object(sym), Object(sym));
add("boxed symbols differ", Object(sym), Object(Symbol("key")));
add("boxed properties", Object.assign(Object("a"), { n: 1 }), Object("a"));
add("errors", new Error("a"), new Error("a"));
add("error messages", new Error("a"), new Error("b"));
add("error classes", new Error("a"), new TypeError("a"));
add("error names", Object.assign(new Error("a"), { name: "X" }), new Error("a"));
add("error causes", new Error("a", { cause: { c: 1 } }), new Error("a", { cause: { c: 1 } }));
add("error causes differ", new Error("a", { cause: 1 }), new Error("a", { cause: 2 }));
add("error cause missing", new Error("a", { cause: undefined }), new Error("a"));
add("error properties", Object.assign(new Error("a"), { code: 1 }), Object.assign(new Error("a"), { code: 2 }));
add("aggregate errors", new AggregateError([1], "a"), new AggregateError([2], "a"));
class Oops extends Error { code: number; constructor(m: string, code: number) { super(m); this.code = code; } }
add("error subclasses", new Oops("a", 1), new Oops("a", 1));
add("error subclasses differ", new Oops("a", 1), new Oops("a", 2));
add("error and object", new Error("a"), { message: "a" });
add("promises", Promise.resolve(1), Promise.resolve(1));
add("weak maps", new WeakMap(), new WeakMap());
add("weak sets", new WeakSet(), new WeakSet());
add("urls", new URL("http://a/b"), new URL("http://a/b"));
add("urls differ", new URL("http://a/b"), new URL("http://a/c"));

// Binary data
add("typed arrays", new Uint8Array([1, 2]), new Uint8Array([1, 2]));
add("typed arrays differ", new Uint8Array([1, 2]), new Uint8Array([1, 3]));
add("typed array subset", new Uint8Array([1, 2, 3]), new Uint8Array([1, 3]));
add("typed array kinds", new Uint8Array([1]), new Int8Array([1]));
add("float zeros", new Float64Array([0]), new Float64Array([-0]));
add("float NaN", new Float32Array([NaN]), new Float32Array([NaN]));
add("typed array properties", Object.assign(new Uint8Array([1]), { n: 1 }), new Uint8Array([1]));
add("buffers", Buffer.from("ab"), Buffer.from("ab"));
add("buffer and Uint8Array", Buffer.from("a"), new Uint8Array([97]));
add("array buffers", new Uint8Array([1, 2]).buffer, new Uint8Array([1, 2]).buffer);
add("array buffers differ", new Uint8Array([1, 2]).buffer, new Uint8Array([1, 3]).buffer);
add("data views", new DataView(new Uint8Array([1]).buffer), new DataView(new Uint8Array([1]).buffer));
add("data views differ", new DataView(new Uint8Array([1]).buffer), new DataView(new Uint8Array([2]).buffer));
add("secret keys", crypto.createSecretKey(Buffer.from("k1")), crypto.createSecretKey(Buffer.from("k1")));
add("secret keys differ", crypto.createSecretKey(Buffer.from("k1")), crypto.createSecretKey(Buffer.from("k2")));

// Cycles
const loop = (extra: any) => { const o: any = { a: 1, ...extra }; o.self = o; return o; };
add("cycles", loop({}), loop({}));
add("cycles differ", loop({ x: 1 }), loop({ x: 2 }));
const unrolled: any = { a: 1 }; unrolled.self = { a: 1, self: unrolled };
add("cycles of two lengths", loop({}), unrolled);
const [tail, inTail]: any[] = [{}, {}]; tail.x = inTail; inTail.x = inTail;
const [two, ofTwo]: any[] = [{}, {}]; two.x = ofTwo; ofTwo.x = two;
const one: any = {}; one.x = one;
add("a cycle of one and of two", one, two);
add("a tail into a cycle and a cycle", tail, two);
add("a cycle entered on one side only", one, tail);
add("a cycle and an open end", loop({}), { a: 1, self: { a: 1, self: { a: 1, self: null } } });
const ring = (): any => { const a: any = [1]; a.push({ a }); return a; };
add("array cycles", ring(), ring());
const selfSet = () => { const s: any = new Set([1]); s.add({ s }); return s; };
add("set cycles", selfSet(), selfSet());
const twice = { a: 1 };
add("one object twice", { x: twice, y: twice }, { x: { a: 1 }, y: { a: 1 } });
add("a value inside itself", { p: { q: twice } }, { p: { q: { a: 1 } } });

const passes = (run: () => void) => { try { run(); return "y"; } catch (e: any) { return e.code === "ERR_ASSERTION" ? "n" : `(${e.name}: ${e.message})`; } };
const bare = new (assert as any).Assert({ skipPrototype: true });
for (const [name, a, b] of pairs) {
  const all = (x: any, y: any) => [
    util.isDeepStrictEqual(x, y) ? "y" : "n",
    passes(() => assert.deepStrictEqual(x, y)),
    passes(() => assert.notDeepStrictEqual(x, y)),
    passes(() => assert.deepEqual(x, y)),
    passes(() => assert.notDeepEqual(x, y)),
    passes(() => assert.partialDeepStrictEqual(x, y)),
    passes(() => bare.deepStrictEqual(x, y)),
  ].join("");
  console.log(name + ":", all(a, b), all(b, a));
}

// A key's getter replaces its entry: the value compared is still the entry's.
const replaced = (value: string) => {
  const key: any = { get x() { if (map.delete(key)) map.set({ x: 9 }, "right"); return 1; } };
  const map = new Map<any, string>([[key, value]]);
  return map;
};
for (const value of ["wrong", "right"]) {
  const other = new Map([[{ x: 1 }, "right"]]);
  console.log("replaced entry", value, util.isDeepStrictEqual(replaced(value), other), passes(() => assert.deepEqual(replaced(value), other)));
}

// A getter that throws reaches the caller; endless values end in a RangeError.
const caught = (run: () => any) => { try { return run(); } catch (e: any) { return `${e.name}: ${e.message}`; } };
console.log(caught(() => util.isDeepStrictEqual({ get x() { throw new TypeError("getter"); } }, { x: 1 })));
const endless = (): any => ({ get next() { return endless(); } });
console.log(caught(() => util.isDeepStrictEqual(endless(), endless())));
