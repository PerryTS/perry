// Members of values of every kind, read by name and by a computed key in
// interpreted code.
const values: Record<string, unknown> = {
  error: new TypeError("a"),
  aggregate: new AggregateError([1], "a"),
  promise: Promise.resolve(1),
  date: new Date(0),
  regexp: /x/g,
  map: new Map([[1, 2]]),
  set: new Set([1]),
  weakMap: new WeakMap(),
  symbol: Symbol("s"),
  bigint: 5n,
  number: 1,
  boolean: true,
  string: "abc",
  array: [1, 2],
  bytes: new Uint8Array(2),
  buffer: new ArrayBuffer(4),
  view: new DataView(new ArrayBuffer(4)),
  function: function (a: number, b: number) {},
  generator: (function* () {})(),
  bare: Object.create(null),
  instance: new (class { m() {} })(),
  proxy: new Proxy([1, 2, 3], {}),
  own: { length: "own", constructor: 1 },
  url: new URL("http://a/b?c"),
};
const names = ["toString", "constructor", "hasOwnProperty", "valueOf", "then", "message", "name", "size", "length", "getTime", "source", "get", "description", "toFixed", "slice", "map", "byteLength", "call", "next", "href", "status", "isPrototypeOf", "nosuch"];
const type = (v: unknown) => (v === null ? "null" : typeof v === "number" ? "number " + v : typeof v);
const named = new Function("type", "v", "return [" + names.map((n) => `type(v.${n})`).join() + "]");
const computed = new Function("type", "v", "names", "return names.map((n) => type(v[n]))");
for (const [kind, value] of Object.entries(values)) {
  const byName = named(type, value);
  console.log(kind, names.filter((_, i) => byName[i] !== "undefined").map((n) => n + ":" + byName[names.indexOf(n)]).join(" "));
  console.log(kind, computed(type, value, names).join() === byName.join());
}
const caught = new Function("f", "try { f(); } catch (e) { return [e.toString(), e.constructor.name, e.hasOwnProperty('message')].join(); }");
console.log(caught(() => { throw new RangeError("far"); }));
