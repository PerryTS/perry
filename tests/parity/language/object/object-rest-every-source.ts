// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=1 PERRY_GC_SCHEDULE_RATE=7
// `{ a, ...rest } = source` copies the own enumerable properties of any source,
// in own-key order, whatever way the source keeps them. The same holds for the
// two serializers below on an object whose number keys were added at run time.
import * as v8 from "node:v8";
import * as querystring from "node:querystring";
import * as names from "./fixtures/object_rest_every_source_helper.ts";

const tag = Symbol("tag");
const text = (v: any): string => {
  if (typeof v === "function") return "function";
  if (v === null || typeof v !== "object") return typeof v === "string" ? JSON.stringify(v) : String(v);
  const parts = Reflect.ownKeys(v).map((k) => {
    const d = Object.getOwnPropertyDescriptor(v, k)!;
    return (d.enumerable ? "" : "hidden ") + String(k) + (d.get ? " accessor" : ": " + text(d.value));
  });
  return "{ " + parts.join(", ") + " }";
};
const say = (what: string, ...v: any[]) => console.log(what + " | " + v.map(text).join(" | "));

const numbers = (...keys: any[]): any => {
  const o: any = {};
  for (const k of keys) o[k] = "v" + String(k);
  return o;
};
const extend = (o: any): any => {
  o.n = "name";
  o[tag] = "symbol";
  o[3] = "three";
  Object.defineProperty(o, "hid", { value: 1, enumerable: false });
  Object.defineProperty(o, "acc", { get() { return "got " + this.n; }, enumerable: true, configurable: true });
  return o;
};
class Point { x = 1; #y = 2; get y() { return this.#y; } }
class Tagged extends Point { t = "t"; }
class Fixed { static s = "static"; static #p = 1; static m() { return Fixed.#p; } }
class List extends Array<any> {}

const sources: [string, () => any][] = [
  ["number keys", () => numbers(7, 5)],
  ["digit strings", () => numbers("7", "5")],
  ["numbers and names", () => numbers(9, "b", 2, "a", 5, 1)],
  ["wide gaps", () => numbers(900, 5, 40, 4000, 4294967295)],
  ["deleted keys", () => { const o = numbers(1, 2, 3, 5, "a"); delete o[2]; delete o[5]; return o; }],
  ["undefined value", () => { const o = numbers(5); o[1] = undefined; return o; }],
  ["hidden number key", () => { const o = numbers(5, 4); Object.defineProperty(o, 4, { enumerable: false }); return o; }],
  ["inherited number keys", () => Object.setPrototypeOf(numbers(6, 1), numbers(5, 4))],
  ["frozen number keys", () => Object.freeze(numbers(5, 1))],
  ["extended", () => extend(numbers(5, 1))],
  ["number keys around a getter", () => { const o = numbers("b", 40, 7); Object.defineProperty(o, 1, { get: () => "one", enumerable: true, configurable: true }); o[4294967294] = "far"; o[12] = "v12"; return o; }],
  ["number keys of an instance", () => { const o: any = new Point(); for (const k of [40, "b", 7, 4294967294, 12]) o[k] = "v" + k; return o; }],
  ["getter that deletes and adds", () => { const o: any = { get first() { delete this.gone; this.late = 1; return "first"; }, gone: 1 }; o.last = 2; return o; }],
  ["array with a far element", () => { const a: any = [1, 2]; a[4294967294] = "far"; Object.defineProperty(a, 3000000000, { get: () => "got", enumerable: true, configurable: true }); a.name = "n"; return a; }],
  ["null prototype", () => Object.assign(Object.create(null), { a: 1, 2: 2 })],
  ["array", () => [1, "two", { three: 3 }]],
  ["array with holes", () => [1, , 3, undefined]],
  ["array with names", () => extend([1, 2])],
  ["array subclass", () => extend(List.from(["p", "q"]))],
  ["arguments", () => (function (..._: any[]) { return arguments; })("a", 1)],
  ["Uint8Array", () => new Uint8Array([1, 2, 3])],
  ["Float64Array", () => new Float64Array([1.5, 2.5])],
  ["BigInt64Array", () => new BigInt64Array([1n])],
  ["Uint8Array with names", () => extend(new Uint8Array([1]))],
  ["Buffer", () => Buffer.from("ab")],
  ["function, one property", () => { const f: any = () => 1; f.only = "one"; return f; }],
  ["function, two properties", () => { const f: any = () => 1; f.n = "one"; f.second = { two: 2 }; return f; }],
  ["function, many properties", () => { const f: any = function () {}; for (let i = 0; i < 20; i++) f["p" + i] = "v" + i; return f; }],
  ["function with captures", () => { const a = { a: 1 }, b = "b"; return extend(() => [a, b]); }],
  ["async function", () => extend(async () => 1)],
  ["bound function", () => extend((() => 1).bind(null))],
  ["bound function with captures", () => { const a = [1]; return extend(function (this: any) { return [this, a]; }.bind({}, 1)); }],
  ["class", () => Fixed],
  ["class, two static fields", () => class { static first = 1; static second = "2"; }],
  ["class with accessors", () => { class C { static n = "n"; static get hidden() { return 1; } } Object.defineProperty(C, "seen", { get() { return "seen " + this.n; }, enumerable: true }); return C; }],
  ["module namespace", () => names],
  ["class with more", () => extend(class { static z = 26; })],
  ["Map", () => extend(new Map([[1, 2]]))],
  ["Set", () => extend(new Set([1]))],
  ["Date", () => extend(new Date(0))],
  ["Error", () => extend(new Error("message"))],
  ["RegExp", () => extend(/a/g)],
  ["Promise", () => extend(Promise.resolve(1))],
  ["proxy of object", () => new Proxy(extend(numbers(5, 1)), {})],
  ["proxy of array", () => new Proxy([1, 2], {})],
  ["proxy of function", () => new Proxy(extend(() => 1), {})],
  ["String object", () => extend(new String("ab"))],
  ["string", () => "a longer string"],
  ["Number object", () => extend(new Number(5))],
  ["number", () => 5],
  ["instance", () => extend(new Point())],
  ["subclass instance", () => new Tagged()],
];
const parameter = ({ acc, ...r }: any) => r;
for (const [name, make] of sources) {
  const { ...all } = make();
  say(name, all);
  const { 1: one, n, ...some } = make();
  say(name + ", names out", one, n, some);
  const zero: any = 0, five = "5", sym: any = tag;
  const { [zero]: z, [five]: f, [sym]: s, ...left } = make();
  say(name + ", computed out", z, f, s, left);
  let r: any;
  ({ n: r, ...r } = make());
  say(name + ", assigned", r);
  say(name + ", parameter", parameter(make()));
}

{
  const { escape, ...others } = querystring;
  say("built-in namespace", escape, Object.keys(others).includes("escape"), others.parse === querystring.parse, others.stringify({ a: 1 }));
}

// The keys of an array whose last element lies far past the others.
{
  const far: any = ["a"];
  far[4000000000] = "far"; far.name = "n"; far[2] = "c";
  say("far element", Reflect.ownKeys(far), Object.getOwnPropertyNames(far));
}

// The rest is a copy: neither object sees a later write to the other.
{
  const from = numbers(5, 1, "a");
  const { a, ...copy } = from;
  copy[5] = "copy"; copy[2] = "new"; from[1] = "source"; delete from[5];
  say("independent", from, copy);
}

// A proxy is asked for each kept key only, in order.
{
  const log: string[] = [];
  const { b, ...kept } = new Proxy({ a: 1, b: 2, 3: 3 } as any, {
    ownKeys: (t) => { log.push("keys"); return Reflect.ownKeys(t); },
    getOwnPropertyDescriptor: (t, k) => { log.push("descriptor " + String(k)); return Reflect.getOwnPropertyDescriptor(t, k); },
    get: (t, k) => { log.push("get " + String(k)); return t[k]; },
  });
  say("traps", kept, log.join(", "));
}

// Getters that allocate, delete and add keys while the copy runs.
{
  const from: any = numbers(8, 2);
  Object.defineProperty(from, "grow", { enumerable: true, get() { delete from.gone; from.late = 1; const a = []; for (let i = 0; i < 2000; i++) a.push({ i, s: "s" + i }); return a.length; } });
  from.gone = 1; from.last = { deep: [1, 2] };
  const { 8: eight, ...copy } = new Proxy(from, {});
  say("getter runs", eight, copy);
}

// Many copies while objects move.
let sum = 0;
for (let i = 0; i < 400; i++) {
  const o: any = {}, f: any = () => i, a: any[] = [];
  for (let k = 0; k < 12; k++) { o[k * 2] = { v: k + i }; f["k" + k] = { v: k }; a.push({ v: i }); }
  o.name = "n" + i;
  const { 4: four, name, ...r } = o, { k3, ...g } = f, { 0: first, ...b } = a as any;
  for (const k in r) sum += r[k].v;
  for (const k in g) sum += g[k].v;
  for (const k in b) sum += b[k].v;
  sum += four.v + k3.v + first.v + name.length;
}
console.log("sum", sum);

for (const o of [numbers(7, 5), numbers(9, "b", 2, "a"), numbers(900, 5), numbers("a")]) {
  say("JSON list", JSON.stringify(o, ["5", "a", "9"]), JSON.stringify([{ o }], ["o", "5"], 1), JSON.stringify(o, [9, 2] as any));
  say("v8", v8.deserialize(v8.serialize(o)));
}
