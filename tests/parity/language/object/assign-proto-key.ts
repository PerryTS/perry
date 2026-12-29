// parity-compile-argv: --allow-computed-proto-writes
// DECISIONS 217: this case writes "__proto__" through a copied key; the flag gives
// the Node treatment tested here.
const val = (v: any): string => (typeof v === "string" ? JSON.stringify(v) : typeof v === "function" ? "function" : v !== null && typeof v === "object" ? show(v) : Object.is(v, -0) ? "-0" : String(v));
const show = (o: any): string => (Array.isArray(o) ? "array" : "") + "{" + Reflect.ownKeys(o).map((k) => String(k) + "=" + val(o[k as any])).join(" ") + "}";
const line = (name: string, f: () => any) => { let r; try { r = f(); } catch (e) { r = (e as Error).name; } console.log(name, "|", typeof r === "string" ? r : r === null || typeof r !== "object" ? val(r) : show(r)); };
const two = (t: any, a: any, b: any): any => Object.assign(t, a, b);
const one = (t: any, a: any): any => Object.assign(t, a);

// A source with an own key "__proto__", which an assignment stores as the prototype.
const protoSources: Record<string, () => any> = { object: () => JSON.parse('{"a":1,"__proto__":{"q":2},"b":3}'), first: () => JSON.parse('{"__proto__":{"q":2},"a":1}'), only: () => JSON.parse('{"__proto__":{"q":2}}'), "a number": () => JSON.parse('{"a":1,"__proto__":7,"b":3}'), null: () => JSON.parse('{"a":1,"__proto__":null,"b":3}'), "with a setter": () => { const s = JSON.parse('{"a":1,"b":3}'); return Object.defineProperty(s, "__proto__", { value: { set b(v: any) { (this as any).seen = v; }, q: 2 }, enumerable: true }); } };
const protoOf = (r: any): string => { const p = Object.getPrototypeOf(r); return p === Object.prototype ? "ordinary" : p === null ? "none" : "own " + Reflect.ownKeys(p).map(String).join(); };
for (const [n, s] of Object.entries(protoSources)) {
  const report = (r: any): string => Reflect.ownKeys(r).map((k) => String(k) + "=" + val(r[k])).join(" ") + "|" + protoOf(r) + "|" + val(r.q) + "|" + String(Object.prototype.hasOwnProperty.call(r, "__proto__"));
  line("proto key, " + n + ", literal", () => report(Object.assign({}, s()))); line("proto key, " + n + ", function", () => report(one({}, s())));
  line("proto key, " + n + ", keys", () => report(one({ b: "old", z: 1 }, s()))); line("proto key, " + n + ", all keys", () => report(one({ a: 0, b: 0 }, s())));
  line("proto key, " + n + ", no prototype", () => report(one(Object.create(null), s()))); line("proto key, " + n + ", no prototype, keys", () => { const t = Object.create(null); t.b = "old"; return report(one(t, s())); });
  line("proto key, " + n + ", two", () => report(two({}, { b: "old" }, s()))); line("proto key, " + n + ", then a source", () => report(two({}, s(), { q: "own", b: 4 }))); line("proto key, " + n + ", spread", () => report({ ...s() }));
}
