// A getter or setter the program puts on a built-in prototype runs on the
// object the property was read from or written to, and `in` runs neither.
let seen: any = 0;
let got: any = 0;
let runs = 0;
const g: any = function (this: any) { seen = this; runs++; return 7; };
const s: any = function (this: any, v: any) { seen = this; got = v; runs++; };
const show = (v: any) => (typeof v === "function" ? "function " + v.name : String(v));
const check = (name: string, o: any, f: () => any) => {
  seen = 0; got = 0; runs = 0;
  const r = f();
  console.log(name, show(r), seen === o, show(got), runs);
};

const makers: Record<string, () => any> = {
  Array: () => [1],
  Date: () => new Date(5),
  Error: () => new TypeError("m"),
  Map: () => new Map(),
  Uint8Array: () => new Uint8Array(2),
  RegExp: () => /x/,
  Function: () => function named() {},
};
const all = (label: string, key: "constructor" | "extra") => {
  const k = [key.slice(0, 3), key.slice(3)].join("");
  for (const name of Object.keys(makers)) {
    if (key === "extra" && name === "Function") continue;
    const o = makers[name](), q: any = { z: 1 }, c = Object.create(o);
    const n = label + " " + name;
    check(n + " get", o, () => (key === "extra" ? o.extra : o.constructor));
    check(n + " key", o, () => o[k]);
    check(n + " Reflect.get", o, () => Reflect.get(o, k));
    check(n + " Reflect.get receiver", q, () => Reflect.get(o, k, q));
    check(n + " below", c, () => c[k]);
    check(n + " in", 0, () => k in o && k in c);
    check(n + " set", o, () => { o[k] = 3; return Object.keys(o).includes(k); });
    check(n + " Reflect.set receiver", q, () => Reflect.set(o, k, 4, q));
    check(n + " set below", c, () => { c[k] = 5; return Object.hasOwn(c, k); });
  }
};
const protos: any[] = [Array, Date, Error, Map, Uint8Array, RegExp];
for (const C of protos) Object.defineProperty(C.prototype, "extra", { get: g, set: s, configurable: true });
all("get and set", "extra");
for (const C of protos) Object.defineProperty(C.prototype, "extra", { get: undefined, set: s });
all("set only", "extra");
for (const C of [...protos, Function]) Object.defineProperty(C.prototype, "constructor", { get: g, set: s, configurable: true });
all("get and set", "constructor");
for (const C of [...protos, Function]) Object.defineProperty(C.prototype, "constructor", { get: undefined, set: s });
all("set only", "constructor");
console.log(Object.getPrototypeOf(new Date(5)) === Date.prototype);
