// Object.assign and object spread with a native handle object on either side.
// A handle is a registry id, not an address: the copy must store where
// `h.k = v` stores and read what `h.k` reads.
function check(name: string, make: () => any): void {
  const a = make();
  const s = Symbol("s");
  const r = Object.assign(a, { extra: 1, other: "two" }, null, { [s]: 3 });
  console.log(name, r === a, a.extra, a.other, a[s], Object.hasOwn(a, "extra"), Object.keys(a).join());
  Object.assign(a, "xy", [7]);
  console.log(name, "indexed", a[0], a[1]);
  Object.assign(a, { get extra() { return 5; } });
  console.log(name, "getter", a.extra);
  const m: any = new Map();
  m.fromMap = 4;
  Object.assign(a, m, a);
  console.log(name, "exotic source", a.fromMap, a.extra);

  const from: any = Object.assign({}, a);
  const spread: any = { ...a };
  console.log(name, "source", from.extra, from[s], spread.other, spread[s], Object.keys(spread).join());
  const hidden = make();
  Object.defineProperty(hidden, "secret", { value: 1, enumerable: false, configurable: true });
  Object.defineProperty(hidden, "seen", { get: () => 9, enumerable: true, configurable: true });
  console.log(name, "attributes", JSON.stringify({ ...hidden }), JSON.stringify(Object.assign({}, hidden)));
  console.log(name, "nothing own", JSON.stringify({ ...make() }));
  console.log(name, "into handle", Object.assign(make(), hidden).seen);
}
check("Blob", () => new Blob(["x"]));
check("File", () => new File(["x"], "a.txt"));
check("FormData", () => new FormData());
check("Request", () => new Request("http://a.b/"));
check("Response", () => new Response("x"));
check("Headers", () => new Headers());

const p = new Proxy({} as any, { set(t, k, v) { t[k] = v; if (typeof k === "string") console.log("set", k); return true; } });
const b: any = new Blob(["abc"]);
b.one = 1;
Object.assign(p, b);
console.log(p.one, b.size);
for (let i = 0; i < 2000; i++) Object.assign(b, { ["k" + (i % 7)]: { i } });
console.log(b.k0.i, b.k6.i, Object.keys(b).length);

for (const w of [new WritableStream(), new TransformStream(), new ReadableStream()] as any[]) {
  const r = Object.assign(w, { extra: 1 }, { other: "two" });
  console.log(w.constructor.name, r === w, w.extra, w.other);
}
