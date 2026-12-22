// An object init is read as node reads it, by the direct constructor and
// through a subclass alike: a list copy, the iterator protocol, or the own
// enumerable properties of a record. The user code it runs may collect.
class C extends URLSearchParams {}
const collect = () => {
  let junk: any[] = [];
  for (let i = 0; i < 2000; i++) junk.push({ i, text: "junk" + i });
  return junk.length;
};
const text = (value: string) => ({ toString() { collect(); return value + "!"; } });
function* pairs(): any {
  collect();
  yield ["g", "1"];
  collect();
  yield new Set(["h", "2"]);
}
const withDeleted = () => {
  const o: any = { a: 1, b: 2, c: 3 };
  delete o.b;
  return o;
};
const withOwnIterator = () => {
  const p: any = new URLSearchParams("p=1");
  p[Symbol.iterator] = pairs;
  return p;
};

// The order of the user code an init runs, and which iterators it closes.
let trace: string[] = [];
const log = (step: string) => { trace.push(step); collect(); };
const iter = (name: string, items: any[], onReturn = () => {}) => ({
  [Symbol.iterator]() {
    let i = 0;
    log(name + ".open");
    return {
      next() { log(name + ".next"); return i < items.length ? { done: false, value: items[i++] } : { done: true }; },
      return() { log(name + ".return"); onReturn(); return {}; },
    };
  },
});
const str = (value: string, fails = false) => ({
  toString() { log(value); if (fails) throw new Error("bad " + value); return value; },
});
const traced = (name: string, target: any) => new Proxy(target, {
  get(t: any, key: any, receiver: any) { log(name + " " + String(key)); return Reflect.get(t, key, receiver); },
});
function* reusedPair(): any {
  const pair = ["k", "1"];
  yield pair;
  pair[1] = "2";
  yield pair;
}
const failingReturn = () => { throw new Error("return"); };
const ownIterator = (pair: any[]) => Object.assign(pair, { [Symbol.iterator]: failingReturn });

const inits: [string, () => any][] = [
  ["empty key", () => ({ "": "x", a: "" })],
  ["integer keys", () => ({ b: 1, 2: "two", 1: "one" })],
  ["getter", () => ({ get g() { collect(); return "got"; }, z: 1 })],
  ["throwing getter", () => ({ get g() { throw new Error("boom"); } })],
  ["non-enumerable", () => Object.defineProperty({ a: 1 }, "h", { value: 2, enumerable: false })],
  ["symbol key", () => ({ a: 1, [Symbol("s")]: 2 })],
  ["symbol value", () => ({ a: Symbol("v") })],
  ["inherited", () => Object.assign(Object.create({ p: 1 }), { o: 2 })],
  ["null prototype", () => Object.assign(Object.create(null), { o: 2 })],
  ["deleted key", withDeleted],
  ["function", () => Object.assign(() => 1, { f: "1" })],
  ["class", () => class { static s = "1"; }],
  ["proxy", () => new Proxy({ a: 1, b: 2 }, {})],
  ["date", () => new Date(0)],
  ["set", () => new Set([["s", "1"]])],
  ["generator", () => pairs()],
  ["own iterator", () => ({ a: 1, [Symbol.iterator]: pairs })],
  ["map entries", () => new Map([["e", "1"]]).entries()],
  ["params entries", () => new URLSearchParams("e=1&f=2").entries()],
  ["headers", () => new Headers({ h: "1" })],
  ["null iterator", () => ({ a: 1, [Symbol.iterator]: null })],
  ["bad iterator", () => ({ [Symbol.iterator]: 1 })],
  ["pair iterable", () => [{ *[Symbol.iterator]() { yield "k"; yield "v"; } }]],
  ["pair string", () => ["ab"]],
  ["pair null", () => [null]],
  ["pair record", () => [{ a: 1 }]],
  ["pair of three", () => [["a", "b", "c"]]],
  ["hole", () => [, ["a", "b"]]],
  ["String object", () => new String("ab")],
  ["typed array", () => new Uint8Array([1])],
  ["subclass instance", () => new C("p=1&q=2&p=3")],
  ["params with own iterator", withOwnIterator],
  ["symbol", () => Symbol("x")],
  ["null", () => null],
  ["lone surrogate", () => ({ "\uD800": "a\uDC00" })],
  ["collecting pairs", () => [[text("k"), text("v")], [text("k2"), text("v2")]]],
  ["colliding keys", () => ({ "\uD800": "a", m: "1", "\uFFFD": "b", "\uD801": "c", n: "2" })],
  ["colliding pairs", () => [["\uD800", "a"], ["\uFFFD", "b"], ["\uD800", "c"]]],
  ["collecting record", () => ({ a: text("1"), b: text("2"), c: text("3") })],
  ["reused pair", () => reusedPair()],
  ["order", () => iter("o", [[str("a"), str("b")], [str("c"), str("d")]])],
  ["bad pair", () => iter("o", [["a", "1"], null, ["b", "2"]])],
  ["bad pair, bad return", () => iter("o", [["a"]], failingReturn)],
  ["bad coercion", () => iter("o", [[str("a"), str("b", true)], ["c", "d"]])],
  ["inner order", () => iter("o", [iter("i", [str("a"), str("b")]), ["c", "d"]])],
  ["inner of three", () => iter("o", [iter("i", [str("a"), str("b"), str("c")])])],
  ["inner empty", () => iter("o", [iter("i", [])])],
  ["inner bad coercion", () => iter("o", [iter("i", [str("a", true), str("b")])])],
  ["array pair with own iterator", () => [ownIterator(["a", "b"])]],
  ["proxy pair", () => [traced("p", ["a", "b"])]],
  ["proxy pair of three", () => [traced("p", ["a", "b", "c"])]],
  ["throwing trap", () => new Proxy({ a: 1 }, { get(t: any, key: any) { log(String(key)); if (key === "a") throw new Error("trap"); return t[key]; } })],
];
const constructors: [string, (init: any) => URLSearchParams][] = [
  ["direct", (init) => new URLSearchParams(init)],
  ["subclass", (init) => new C(init)],
];
for (const [name, make] of inits) {
  for (const [how, construct] of constructors) {
    trace = [];
    try {
      const params = construct(make());
      console.log(name, how, params.toString(), params.size);
    } catch (e: any) {
      console.log(name, how, e.name, e.code, e.message);
    }
    if (trace.length) console.log("  " + trace.join(" | "));
  }
}

// A replaced prototype iterator still copies the list and is never called.
const prototype: any = URLSearchParams.prototype;
const original = prototype[Symbol.iterator];
let calls = 0;
prototype[Symbol.iterator] = function* () { calls++; yield ["replaced", "1"]; };
for (const [how, construct] of constructors) {
  console.log("replaced iterator", how, construct(new URLSearchParams("a=1")).toString(), calls);
}
prototype[Symbol.iterator] = original;
