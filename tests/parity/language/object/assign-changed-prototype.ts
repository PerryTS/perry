// Object.assign while a prototype of the target has a property with the name of a source key.
const val = (v: any): string => (typeof v === "string" ? JSON.stringify(v) : v !== null && typeof v === "object" ? JSON.stringify(v) : String(v));
const own = (o: any): string => Reflect.ownKeys(o).map((k) => String(k) + "=" + val(o[k])).join(" ");
const one = (t: any, s: any): any => Object.assign(t, s); const two = (t: any, a: any, b: any): any => Object.assign(t, a, b);
const source = { a: 1, b: "two", c: [3], d: null }, other = { d: 4, b: 5, e: 6 }, long: any = {}; for (let i = 0; i < 70; i++) long["k" + i] = i; long.b = "last";
const shared: any = {}; const under = (o: any): any => Object.setPrototypeOf(o, shared); class Base { a = 0; z = 0; } Object.setPrototypeOf(Base.prototype, shared);
const targets: Record<string, () => any> = { fresh: () => Object.create(shared), "a new prototype": () => under({}), some: () => under({ a: 0, x: 1 }), "the key": () => under({ b: 0 }), all: () => under({ d: 0, c: 0, b: 0, a: 0 }), entries: () => under(Object.fromEntries([["c", 0]])), other: () => ({}), "two up": () => Object.create(Object.create(shared, { a: { value: "inherited", writable: true, configurable: true } })), instance: () => new Base(), wide: () => { const o: any = Object.create(shared); for (let i = 0; i < 30; i++) o["w" + i] = i; return o; }, array: () => under([1]) };
const seen: string[] = [];
const kinds: Record<string, () => PropertyDescriptor> = {
  setter: () => ({ set(v) { seen.push("set " + val(v) + " on " + Reflect.ownKeys(this as any).length); }, get: () => "got", configurable: true }), "getter only": () => ({ get: () => "got", configurable: true }),
  "read-only": () => ({ value: "fixed", writable: false, configurable: true }), data: () => ({ value: "plain", writable: true, configurable: true }), "listed data": () => ({ value: "plain", writable: true, enumerable: true, configurable: true }),
};
const run = (label: string): void => {
  for (const [n, make] of Object.entries(targets)) for (const [m, copy] of Object.entries({ call: (t: any) => Object.assign(t, source), function: (t: any) => one(t, source), "two sources": (t: any) => two(t, other, source), "long source": (t: any) => one(t, long) })) {
    seen.length = 0; const t = make(); let r: string; try { r = String(copy(t) === t); } catch (e) { r = (e as Error).name; }
    console.log(label, "|", n, "|", m, "|", r, "|", own(t).slice(0, 200), "|", Reflect.ownKeys(t).length, "|", val(t.b), "|", seen.join());
  }
  seen.length = 0; let r: string; try { r = own(Object.assign(Object.create(shared), source)); } catch (e) { r = (e as Error).name; } console.log(label, "| literal |", r, "|", seen.join(), "| spread |", own({ ...source }));
};
run("before");
for (const key of ["b", "d", "a"]) for (const [k, make] of Object.entries(kinds)) {
  Object.defineProperty(shared, key, make());
  try { run(k + " " + key); } finally { delete shared[key]; }
  seen.length = 0; const t = one(Object.create(shared), source); console.log("removed", k, key, "|", own(t), "|", seen.length, "|", key in shared);
}
run("after");
