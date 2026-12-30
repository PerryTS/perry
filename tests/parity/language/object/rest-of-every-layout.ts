// `const { a, ...rest } = source`: what `rest` holds for sources of every kind,
// each read three times at one place: the later reads take the remembered way.
const show = (label: string, value: any) =>
  console.log(label, JSON.stringify(Object.keys(value)), JSON.stringify(value), Object.getOwnPropertySymbols(value).length,
    Object.getPrototypeOf(value) === Object.prototype);
const thrice = (label: string, make: () => any) => {
  for (let i = 0; i < 3; i++) {
    const { a, b: renamed, ...rest } = make();
    show(`${label} ${String(a)} ${String(renamed)}`, rest);
  }
};
const sym = Symbol("s");
thrice("plain", () => ({ a: 1, b: 2, c: 3, d: "four", e: { f: 1 } }));
thrice("none left", () => ({ a: 1, b: 2 }));
thrice("lacks both", () => ({ c: 1, d: 2 }));
thrice("empty", () => ({}));
thrice("undefined values", () => ({ a: undefined, b: null, c: undefined, d: null }));
thrice("order", () => ({ z: 1, a: 2, y: 3, b: 4, x: 5 }));
thrice("index keys", () => ({ q: 0, 10: "ten", a: 1, 2: "two", b: 2, 1: "one" }));
thrice("symbol", () => ({ a: 1, [sym]: 2, c: 3 }));
thrice("string", () => "héy" as any);
thrice("number", () => 5 as any);
thrice("array", () => [1, , 3] as any);
thrice("frozen", () => Object.freeze({ a: 1, b: 2, c: 3 }));
thrice("sealed", () => Object.seal({ a: 1, c: 3 }));
thrice("null prototype", () => Object.assign(Object.create(null), { a: 1, c: 3 }));
thrice("inherited", () => Object.assign(Object.create({ a: "up", p: "up" }), { b: 1, c: 2 }));
thrice("hidden", () => Object.defineProperty({ a: 1, c: 2 } as any, "h", { value: 3, enumerable: false }));
thrice("deleted", () => { const o: any = { a: 1, c: 2, d: 3, e: 4 }; delete o.d; return o; });
thrice("added", () => { const o: any = {}; for (const k of ["c", "a", "d", "b", "e"]) o[k] = k; return o; });
thrice("many", () => { const o: any = {}; for (let i = 0; i < 70; i++) o["k" + i] = i; o.a = 1; return o; });
thrice("wide", () => ({ a: 1, k1: 1, k2: 2, k3: 3, k4: 4, k5: 5, k6: 6, k7: 7, k8: 8, k9: 9, k10: 10, b: 2, k11: 11 }));
thrice("instance", () => new (class { a = 1; c = 2; #p = 3; m() { return this.#p; } })());
thrice("proto key", () => { const o: any = { a: 1, c: 2 }; Object.defineProperty(o, "__proto__", { value: 7, enumerable: true, configurable: true, writable: true }); return o; });
thrice("proxy", () => new Proxy({ a: 1, b: 2, c: 3 }, {
  ownKeys(t) { console.log("ownKeys"); return Reflect.ownKeys(t); },
  getOwnPropertyDescriptor(t, k) { console.log("descriptor", String(k)); return Reflect.getOwnPropertyDescriptor(t, k); },
  get(t, k) { console.log("get", String(k)); return Reflect.get(t, k); },
}));
thrice("getters", () => ({
  get c() { console.log("get c"); return 1; },
  get a() { console.log("get a"); return 2; },
  get d() { console.log("get d"); return 3; },
}));
thrice("getter that changes the source", () => {
  const o: any = { get c() { delete o.d; o.e = 9; return 1; }, d: 2, e: 3, f: 4 };
  return o;
});
for (const bad of [null, undefined]) {
  try { const { a, ...rest } = bad as any; show("bad", rest); } catch (e: any) { console.log(e.constructor.name, e.message); }
}
// The result is an object of its own: extensible, with the usual prototype.
{
  const source = Object.freeze({ a: 1, c: { deep: 1 }, d: 2 });
  for (let i = 0; i < 3; i++) {
    const { a, ...rest } = source as any;
    rest.d = i; rest.extra = i; delete rest.c;
    console.log(rest, source, Object.getPrototypeOf(rest) === Object.prototype, Object.isExtensible(rest));
  }
}
// Values of every kind stay alive over collections.
{
  let total = 0;
  const kept: any[] = [];
  for (let i = 0; i < 20000; i++) {
    const { a, ...rest } = { a: i, name: "n" + i, list: [i], half: i / 2 } as any;
    if (i % 100 === 0) kept.push(rest);
    total += rest.list[0] + rest.half + rest.name.length;
  }
  console.log(total, kept.every((r, i) => r.name === "n" + i * 100 && r.list[0] === i * 100 && !("a" in r)));
}
// One place, sources of many shapes.
{
  const shapes = [{ a: 1, x: 1 }, { x: 1, a: 1 }, { y: 1 }, { a: 1, x: 1, y: 2 }, { a: 0 }] as any[];
  const seen: string[] = [];
  for (let i = 0; i < 25; i++) { const { a, ...rest } = shapes[i % 5]; seen.push(JSON.stringify(rest)); }
  console.log(new Set(seen).size, seen.slice(0, 5).join());
}
function parameters({ a, ...rest }: any, ...others: any[]) { return [a, rest, others.length]; }
console.log(parameters({ a: 1, b: 2 }), parameters({ b: 3 }, 1, 2));
const { env: { PATH, ...environment } } = process;
console.log("PATH" in environment, Object.keys(environment).length === Object.keys(process.env).length - 1);
