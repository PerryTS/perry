// A program can add properties to a Map, a Set, a Promise, a Date or an Error. Object.values,
// Object.entries and JSON.stringify read them as they read those of any other object.
import { StringDecoder } from "node:string_decoder";
class Cache extends Map { label = "cache"; }
const kinds: [string, () => any][] = [
  ["Map", () => new Map([["key", 1]])], ["Map subclass", () => new Cache()], ["Set", () => new Set([1])],
  ["Promise", () => Promise.resolve(1)], ["Error", () => new Error("e")], ["Date", () => new Date(0)], ["Object", () => ({})],
];
const churn = (): number => { const kept: any[] = []; for (let i = 0; i < 300; i++) kept.push({ i, text: "t" + i }); return kept.length; };
const attempt = (f: () => any): string => { try { return String(f()); } catch (e) { return (e as Error).name; } };
const toJSON = (kind: string, make: () => any): void => {
  const own = make();
  own.toJSON = function (key: string) { return { own: this === own, key }; };
  console.log(kind, "| toJSON |", JSON.stringify({ a: own }), JSON.stringify(own, null, 1), JSON.stringify([own], ["own"]));
  console.log(kind, "| toJSON |", JSON.stringify(own, (_, v) => v), JSON.stringify({ own }, (_, v) => v, 1));
  // The value that toJSON returns is written without a second call.
  let calls = 0;
  const result = make();
  result.toJSON = () => { calls++; return "again"; };
  const holder = { toJSON: () => result };
  console.log(kind, "| result |", JSON.stringify(holder), JSON.stringify([holder], null, 1), JSON.stringify(holder, (_, v) => v), JSON.stringify(holder, ["a"]), calls);
  // toJSON is read once, before the key of the member: without a JSON text the member is left out.
  let reads = 0;
  const absent = make();
  Object.defineProperty(absent, "toJSON", { get() { reads++; return reads % 2 ? undefined : () => "second read"; } });
  const once = (f: () => string | undefined): string => { reads = 0; return f() + " " + reads; };
  console.log(kind, "| read once |", once(() => JSON.stringify(absent)), once(() => JSON.stringify(absent, null, 1)), once(() => JSON.stringify({ absent })), once(() => JSON.stringify([absent], null, 1)), once(() => JSON.stringify({ absent }, null, 1)), once(() => JSON.stringify(absent, (_, v) => v)), once(() => JSON.stringify({ absent }, ["absent"])));
  const dropped = make();
  dropped.toJSON = () => undefined;
  const members = { a: dropped, b: 1, c: dropped };
  console.log(kind, "| left out |", JSON.stringify(dropped), JSON.stringify(members), JSON.stringify([members, members, { a: dropped, b: dropped, c: dropped }]), JSON.stringify([{ a: 1, b: 2 }, { a: dropped, b: 2 }, { a: 1, b: dropped }]), JSON.stringify([dropped]), JSON.stringify(members, null, 1), JSON.stringify(members, (_, v) => v), JSON.stringify(members, ["c", "b"]));
  let found = 0;
  const self = make();
  self.toJSON = function () { found++; return this; };
  JSON.stringify({ a: self, b: [self] }, (k, v) => (k === "a" ? 1 : v));
  console.log(kind, "| replaced |", found);
  JSON.stringify(own, () => 1);
  JSON.stringify({ own }, (k, v) => (k === "own" ? 1 : v));
  console.log(kind, "| again |", JSON.stringify(own), JSON.stringify(own, null, 1));
};
for (const [kind, make] of kinds) {
  const o = make();
  o.name = "users"; o.count = 1; o.deep = { x: [1, 2] }; o.none = undefined; o.call = () => 1; o[Symbol("s")] = 1;
  Object.defineProperty(o, "hidden", { value: 1, enumerable: false });
  console.log(kind, "| values |", Object.values(o).map((v) => typeof v).join(), "|", Object.values(o).slice(-6, -2).map((v) => JSON.stringify(v)).join());
  console.log(kind, "| entries |", Object.entries(o).map(([k, v]) => k + "=" + (typeof v === "function" ? "f" : JSON.stringify(v))).join());
  console.log(kind, "| JSON |", JSON.stringify(o), JSON.stringify([o, { o }]), JSON.stringify(make()));
  console.log(kind, "| indent |", JSON.stringify({ o }, null, 2));
  console.log(kind, "| function |", JSON.stringify(o, function (k, v) { return this === o && k === "count" ? "one" : v; }), JSON.stringify(o, (_, v) => v, 1));
  console.log(kind, "| list |", JSON.stringify(o, ["count", "deep", "x"]), JSON.stringify({ o }, ["o", "name"], 1));
  // A getter gets the object itself, can delete a later key, and can allocate.
  const live = make();
  const seen: boolean[] = [];
  live.first = { v: 1 };
  Object.defineProperty(live, "size2", { enumerable: true, get() { seen.push(this === live); delete live.later; return churn(); } });
  live.later = 1;
  live.last = "end";
  console.log(kind, "| getter |", JSON.stringify(Object.entries(live)), seen.join());
  live.later = 1;
  console.log(kind, "| getter |", JSON.stringify(Object.values(live)));
  live.later = 1;
  console.log(kind, "| getter |", JSON.stringify(live));
  const named = make();
  named["名前"] = "ü"; named["é"] = 2;
  console.log(kind, "| names |", JSON.stringify(Object.entries(named)), JSON.stringify(Object.values(named)), JSON.stringify(named));
  if (kind !== "Date") toJSON(kind, make);
  const empty = make();
  empty[""] = 42; empty.x = 1;
  console.log(kind, "| empty name |", JSON.stringify(Object.values(empty)), JSON.stringify(Object.entries(empty)), JSON.stringify(empty));
  const shown = make();
  Object.defineProperty(shown, "g", { enumerable: true, get() { Object.defineProperty(shown, "later", { enumerable: true }); Object.defineProperty(shown, "last", { enumerable: false }); return 0; } });
  Object.defineProperty(shown, "later", { value: 1, enumerable: false, configurable: true });
  shown.last = 2;
  console.log(kind, "| shown |", JSON.stringify(Object.entries(shown)), Object.keys(shown).join());
  const circular = make();
  circular.self = circular;
  console.log(kind, "| circular |", attempt(() => JSON.stringify(circular)));
}
// The same reads on an object of the platform, and members of one shape whose values are objects.
const headers: any = new Headers();
headers[""] = 1;
Object.defineProperty(headers, "g", { enumerable: true, configurable: true, get() { delete headers.later; return this === headers; } });
headers.later = 1; headers.last = 2;
console.log("Headers |", JSON.stringify(Object.entries(headers)), JSON.stringify(Object.values(headers)));
const decoder: any = new StringDecoder("utf8");
decoder.extra = 1;
const list = (): string => JSON.stringify(Object.entries(decoder)) + " " + JSON.stringify(Object.values(decoder));
console.log("StringDecoder |", list());
Object.defineProperty(decoder, "g", { enumerable: true, get() { return 2; } });
console.log("StringDecoder |", list());
class Hidden { toJSON() { return undefined; } }
const row = () => ({ first: new Hidden(), id: 1, last: new Hidden() });
console.log("rows |", JSON.stringify([row(), row(), { first: new Hidden(), id: 2, last: { toJSON: () => 3 } }]), JSON.stringify([{ v: null }, { v: new Hidden() }, { v: { x: 1 } }]));
// A typed array, an ArrayBuffer or a DataView with a toJSON of its own takes the same path: one read, and no member without a text.
for (const make of [() => new Uint8Array([1, 2]), () => new Float64Array(1), () => new ArrayBuffer(2), () => new DataView(new ArrayBuffer(2))] as (() => any)[]) {
  let reads = 0;
  const view = (answer: any): any => { const v = make(); v.added = 1; Object.defineProperty(v, "toJSON", { configurable: true, get() { reads++; return answer; } }); return v; };
  const none = view(() => undefined), text = view((key: string) => "key " + key), self = view(function (this: any) { return this; }), absent = view(undefined);
  for (const run of [(v: any) => JSON.stringify(v), (v: any) => JSON.stringify(v, null, 1), (v: any) => JSON.stringify(v, (_, x) => x), (v: any) => JSON.stringify(v, ["a", "b", "added", "0"])])
    console.log("view |", run({ a: none, b: text }), run([{ a: 1, b: 1 }, { a: none, b: text }]), run([none, text]), run({ a: self, b: absent }), run(self), run(absent), reads);
}
// An indented array asks each element for its toJSON once, before it writes the element.
let asked = 0;
const nested: any = [1, 2];
nested.toJSON = (key: string) => { asked++; return "nested " + key; };
const quiet: any = [3];
Object.defineProperty(quiet, "toJSON", { get() { asked++; return undefined; } });
class Asked { get toJSON() { asked++; return undefined; } }
const boxed: any = Object(1);
boxed.toJSON = () => { asked++; return "boxed"; };
console.log("indented array |", JSON.stringify([{ toJSON: () => () => 1 }, { toJSON: () => undefined }, { toJSON: () => Symbol("s") }, nested, quiet, [nested], new Asked(), boxed, new Map(), new Proxy({ x: 1 }, {}), Object(1), new Date(0), null], null, 1), asked);
// A getter that deletes the last property of a view, and a callable proxy that answers with itself the first time.
for (const run of [(v: any) => JSON.stringify(v), (v: any) => JSON.stringify(v, null, 1), (v: any) => JSON.stringify(v, (_, x) => x), (v: any) => JSON.stringify(v, ["a", "b", "0"])]) {
  const once = (make: () => any): any => { const v = make(); Object.defineProperty(v, "toJSON", { configurable: true, get() { delete v.toJSON; return undefined; } }); return v; };
  for (const make of [() => Buffer.from([1]), () => new Uint8Array([1]), () => new DataView(new ArrayBuffer(1))]) console.log("last |", run({ a: once(make) }), run([once(make)]), run(once(make)));
  let calls = 0;
  const p: any = new Proxy(function () {}, { get: (target, key, receiver) => (key === "toJSON" ? () => (++calls === 1 ? p : 7) : Reflect.get(target, key, receiver)) });
  console.log("proxy |", run({ a: p, b: { toJSON() { return [p]; } } }), calls);
}
