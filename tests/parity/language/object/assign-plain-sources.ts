// Object.assign from plain objects: the keys in the order they were added, the
// last value of a key, one target object, and every store that code can see.
const val = (v: any): string => (typeof v === "string" ? JSON.stringify(v) : typeof v === "function" ? "function" : v !== null && typeof v === "object" ? show(v) : Object.is(v, -0) ? "-0" : String(v));
const show = (o: any): string => (Array.isArray(o) ? "array" : "") + "{" + Reflect.ownKeys(o).map((k) => String(k) + "=" + val(o[k as any])).join(" ") + "}";
const walk = (o: any): string => { const names: string[] = []; for (const k in o) names.push(k); return names.join() + "|" + Object.keys(o).join() + "|" + Object.entries(o).map(([k, v]) => k + ":" + val(v)).join() + "|" + JSON.stringify(o) + "|" + show({ ...o }) + "|" + show(Object.assign({}, o)); };
const line = (name: string, f: () => any) => { let r; try { r = f(); } catch (e) { r = (e as Error).name; } console.log(name, "|", typeof r === "string" ? r : r === null || typeof r !== "object" ? val(r) : show(r)); };

// Written at the call, by a function, from a variable, with other reads of the result.
const generic = (t: any, ...s: any[]): any => Object.assign(t, ...s);
const two = (t: any, a: any, b: any): any => Object.assign(t, a, b);
const one = (t: any, a: any): any => Object.assign(t, a);
const forward = { a: 1, b: "x", c: null, d: true, e: 2.5, f: undefined, g: [1, 2], h: { i: 1 } }, backward = { h: 1, g: 2, f: 3, e: 4, d: 5, c: 6, b: 7, a: 8 };
const made: any = {}; for (const k of ["c", "a", "e"]) made[k] = k + k;
const parsed = JSON.parse('{"b":1,"a":{"c":2},"z":[3]}');
const long: any = Object.fromEntries(Array.from({ length: 40 }, (_, i) => ["key" + ((i * 7) % 40), i]));
const sources: Record<string, any> = { forward, backward, made, parsed, long, none: {}, one: { d: -0 }, index: { b: 1, 7: "seven", a: 2, 1: "one" }, functions: { f() { return 1; }, g: () => 2 } };
for (const [n, s] of Object.entries(sources)) {
  line(n, () => walk(Object.assign({}, s))); line(n + " read", () => { const r: any = Object.assign({}, s); return val(r.a) + val(r.b) + val(r.c) + val(r.h) + "|" + walk(r); });
  line(n + " function", () => { const r = one({}, s); return val(r.a) + val(r.d) + "|" + walk(r); });
  line(n + " keys", () => walk(one({ x: 1, a: "old", y: 2 }, s))); line(n + " array target", () => one([], s)); line(n + " no prototype", () => walk(one(Object.create(null), s)));
  for (const [m, t] of Object.entries(sources)) line(n + " over " + m, () => walk(two({}, s, t)));
  line(n + " itself", () => { const t = { ...s }; return String(Object.assign(t, t) === t) + walk(t); });
  line(n + " later", () => { const r: any = Object.assign({}, s); r.last = 1; delete r.a; r.a = "again"; r.b = "b"; return walk(r); });
}

// The order in which keys were added, whatever the order of the reads and of the literal.
const read = (o: any): string => val(o.q) + val(o.p) + val(o.o) + val(o.n);
for (const s of [{ n: 1, o: 2, p: 3, q: 4 }, { q: 1, p: 2, o: 3, n: 4 }, { p: 1, n: 2 }, { o: 1 }, { o: "s", q: 2, n: null }] as any[]) {
  line("order", () => { const t: any = {}; const r = Object.assign(t, s); return read(t) + String(r === t) + walk(t); });
  line("order, a store before", () => { const t: any = {}; t.o = "first"; Object.assign(t, s); return read(t) + walk(t); });
  line("order, a store after", () => { const t: any = {}; Object.assign(t, s); t.n = "last"; t.q = "last"; return read(t) + walk(t); });
  line("order, two", () => { const t: any = {}; Object.assign(t, { p: "early" }, s, { n: "late", m: 0 }); return read(t) + walk(t); });
  line("order, a deleted key", () => { const t: any = {}; t.n = 0; t.o = 0; delete t.n; Object.assign(t, s); return read(t) + walk(t); });
}

// A value of another kind over a number, and reads of the field afterwards.
type P = { x: number; y: number; label?: any }; const sum = (p: P): number => p.x + p.y; const half = (p: P): number => p.x / 2;
for (const v of ["7", { valueOf: () => 7 }, null, undefined, true, 7.5, -0, NaN, [7], 2 ** 40, 7n] as any[]) {
  line("over a number", () => { const p: P = { x: 1, y: 2 }; let before = 0; for (let i = 0; i < 20; i++) before += sum(p); Object.assign(p, { x: v }); let after: any; try { after = sum(p); } catch (e) { after = (e as Error).name; } return before + " " + val(after) + " " + typeof p.x + " " + walk({ y: p.y }); });
  line("and back", () => { const p: P = { x: 1.5, y: 2 }; Object.assign(p, { x: v, label: v }); Object.assign(p, { x: 3 }, { label: 4 }); return half(p) + " " + sum(p) + " " + walk(p); });
  line("class", () => { class C { x = 1; y = 2; total() { return this.x + this.y; } } const c = new C(); Object.assign(c, { x: v, z: v }); let r: any; try { r = c.total(); } catch (e) { r = (e as Error).name; } return val(r) + " " + typeof c.x + " " + Object.keys(c).join(); });
}

// Several sources: an earlier one, a getter or a setter changes what the later step finds.
const log: string[] = []; const seen = (name: string, f: () => any) => { log.length = 0; line(name, () => { let r; try { r = val(f()); } catch (e) { r = (e as Error).name; } return log.join(" ") + "|" + r; }); };
seen("getter adds to the target", () => { const t: any = {}; return Object.assign(t, { a: 1 }, { get b() { t.c = "early"; return 2; } }, { c: 3, d: 4 }); });
seen("getter freezes the target", () => { const t: any = {}; try { return Object.assign(t, { a: 1 }, { get b() { Object.freeze(t); return 2; } }, { c: 3 }); } finally { log.push(show(t)); } });
seen("getter changes the next source", () => { const n: any = { x: 1, y: 2 }; return Object.assign({}, { get a() { delete n.x; n.z = 3; return 1; } }, n); });
seen("getter gives the target a prototype", () => { const t: any = {}; return Object.assign(t, { get a() { Object.setPrototypeOf(t, { set b(v: any) { log.push("b=" + v); } }); return 1; } }, { b: 2, c: 3 }); });
seen("setter on the target", () => Object.assign({ set b(v: any) { log.push("b=" + v); } } as any, { a: 1, b: 2, c: 3 }));
seen("setter that changes the source", () => { const s: any = { a: 1, b: 2, c: 3 }; return Object.assign({ set a(v: any) { log.push("a=" + v); delete s.b; s.c = "changed"; } } as any, s); });
seen("inherited setter", () => Object.assign(Object.create({ set b(v: any) { log.push("b=" + v); } }), { a: 1, b: 2, c: 3 }));
seen("inherited read-only", () => { const t = Object.create(Object.freeze({ b: 0 })); try { return Object.assign(t, { a: 1, b: 2, c: 3 }); } finally { log.push(show(t)); } });
seen("inherited data", () => Object.assign(Object.create({ b: 0 }), { a: 1, b: 2, c: 3 }));
seen("read-only", () => { const t = Object.defineProperty({ z: 0 } as any, "b", { value: 0, enumerable: true }); try { return Object.assign(t, { a: 1, b: 2, c: 3 }); } finally { log.push(show(t)); } });
for (const [n, f] of Object.entries({ frozen: Object.freeze, sealed: Object.seal, closed: Object.preventExtensions })) {
  seen(n, () => { const t = f({ a: 0, b: 0 }); try { return Object.assign(t, { b: 1, c: 2 }); } finally { log.push(show(t)); } }); seen(n + ", own keys", () => Object.assign(f({ a: 0, b: 0 }), { b: 1 })); seen(n + ", empty", () => Object.assign(f({}), { b: 1 })); seen(n + ", nothing", () => Object.assign(f({}), {}));
}
seen("symbols", () => { const s = Symbol("s"), u = Symbol("u"); return Object.assign({ [u]: 0 }, { a: 1, [s]: 2 }, { [u]: 3, b: 4 }); });
seen("not enumerable", () => Object.assign({}, Object.defineProperty({ a: 1, b: 2 }, "a", { enumerable: false })));
seen("proxy target", () => Object.assign(new Proxy({} as any, { set(t, k, v) { log.push("set " + String(k)); t[k] = v; return true; } }), { a: 1, b: 2 }));
seen("proxy source", () => Object.assign({}, new Proxy({ a: 1, b: 2 }, { ownKeys(t) { log.push("keys"); return Reflect.ownKeys(t); }, get(t, k) { log.push("get " + String(k)); return (t as any)[k]; } })));
seen("instance", () => { class A { a = 1; #p = 2; get g() { return 3; } p() { return this.#p; } } return Object.assign({}, new A()); });
seen("descriptors", () => Object.entries(Object.getOwnPropertyDescriptors(Object.assign({}, { a: 1 }, { b: "x" }))).map(([k, d]) => k + JSON.stringify(d)).join());
seen("same shape, own values", () => { const s = { a: 1, b: [1] }; const x: any = Object.assign({}, s), y: any = Object.assign({}, s); x.a = 2; x.c = 3; return [show(x), show(y), show(s), String(x.b === y.b)].join(); });
seen("prototype of others", () => { const p: any = {}; const c = Object.create(p); const before = c.a; Object.assign(p, { a: 1, b: 2 }); return [before, c.a, c.b, show(c)].join(); });

// Targets that hold some of the keys, and copies whose later keys need another store than the first.
const eight = { a: 1, b: "two", c: 3, d: null, e: 5.5, f: [6], g: true, h: undefined }, names = Object.keys(eight);
const wide = (n: number): any => { const o: any = {}; for (let i = 0; i < n; i++) o["w" + i] = i; return o; };
const parts: Record<string, string[]> = { first: ["a", "b", "c"], last: ["f", "g", "h"], alternating: ["b", "d", "f", "h"], reversed: ["h", "e", "a"], one: ["d"], others: ["x", "c", "y"], all: names };
const bases: Record<string, () => any> = { literal: () => ({}), "no prototype": () => Object.create(null), "from entries": () => Object.fromEntries([]), "of a prototype": () => Object.create({ c: "inherited", q: 1 }), wide: () => wide(30) };
for (const [b, base] of Object.entries(bases)) for (const [n, keys] of Object.entries(parts)) {
  const make = (): any => { const t = base(); for (const k of keys) t[k] = "old " + k; return t; };
  line("some keys, " + b + ", " + n, () => { const t = make(); const r = one(t, eight); return String(r === t) + walk(t); });
  line("some keys, again, " + b + ", " + n, () => { const t = make(); two(t, eight, { h: "new", z: 1, a: "new" }); return walk(t); });
  line("some keys, wide source, " + b + ", " + n, () => { const t = make(); t.w3 = "old"; t.w70 = "old"; one(t, wide(80)); one(t, eight); return walk(t); });
  for (const [m, f] of Object.entries({ frozen: Object.freeze, sealed: Object.seal, closed: Object.preventExtensions })) line("some keys, " + m + ", " + b + ", " + n, () => { const t = f(make()); let e = ""; try { one(t, eight); } catch (x) { e = (x as Error).name; } return e + walk(t); });
  for (const at of ["a", "d", "h"]) {
    line("some keys, read-only " + at + ", " + b + ", " + n, () => { const t = Object.defineProperty(make(), at, { value: "fixed", writable: false, enumerable: true, configurable: true }); let e = ""; try { one(t, eight); } catch (x) { e = (x as Error).name; } return e + walk(t); });
    line("some keys, setter " + at + ", " + b + ", " + n, () => { const calls: string[] = []; const t = Object.defineProperty(make(), at, { get: () => "got", set(v) { calls.push(at + "=" + val(v) + " of " + Object.keys(t).join("")); }, enumerable: true, configurable: true }); one(t, eight); return calls.join() + walk(t); });
    line("some keys, inherited setter " + at + ", " + b + ", " + n, () => { const calls: string[] = []; const t = make(); Object.setPrototypeOf(t, { set [at](v: any) { calls.push(at + "=" + val(v) + " of " + Object.keys(t).join("")); } }); one(t, eight); return calls.join() + walk(t); });
    line("some keys, setter that closes " + at + ", " + b + ", " + n, () => { const calls: string[] = []; const t = Object.defineProperty(make(), at, { set(v) { calls.push(val(v)); Object.preventExtensions(t); }, enumerable: true, configurable: true }); let e = ""; try { one(t, eight); } catch (x) { e = (x as Error).name; } return e + calls.join() + Object.keys(t).join() + JSON.stringify(t); });
  }
}
// Names that are stored another way, between ordinary ones.
for (const odd of ["#p", "7", "-1", "", "a b", "constructor", "toString", "length", "\u00e9", "x".repeat(120)]) for (const [b, base] of Object.entries(bases)) {
  const s: any = { a: 1, b: 2 }; s[odd] = "odd"; s.c = 3; s.d = 4;
  line("odd name " + odd.slice(0, 12) + ", " + b, () => { const t = base(); t.c = "old"; one(t, s); const u = base(); one(u, s); one(u, s); return walk(t) + walk(u); });
}

// Many targets that live on, with values that are objects.
const kept: any[] = []; for (let i = 0; i < 4000; i++) { const t: any = i & 1 ? {} : { id: "old", more: null }; kept.push(Object.assign(t, { id: i, at: { i } }, i % 3 ? { name: "n" + i, at: [i] } : null, i % 5 ? { more: { deep: { i } } } : { z: i })); }
let bad = 0; kept.forEach((k, i) => { if (k.id !== i || (i % 3 ? k.at[0] !== i || k.name !== "n" + i : k.at.i !== i) || (i % 5 ? k.more.deep.i !== i : k.z !== i)) bad++; }); console.log("kept", bad, show(kept[0]), show(kept[1]), show(kept[7]));
