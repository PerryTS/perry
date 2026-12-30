// Object.assign onto objects that got their keys one by one under names made while the program runs.
const val = (v: any): string => (typeof v === "string" ? JSON.stringify(v) : typeof v === "function" ? "function" : v !== null && typeof v === "object" ? JSON.stringify(v) : Object.is(v, -0) ? "-0" : String(v));
const own = (o: any): string => Reflect.ownKeys(o).map((k) => { const d: any = Object.getOwnPropertyDescriptor(o, k); return String(k) + "=" + ("value" in d ? val(d.value) : "accessor") + (d.writable === false ? "r" : "") + (d.enumerable ? "" : "h") + (d.configurable ? "" : "c"); }).join(" ");
const one = (t: any, s: any): any => Object.assign(t, s); const two = (t: any, a: any, b: any): any => Object.assign(t, a, b);
const log: string[] = [];
const line = (name: string, f: () => any): void => { log.length = 0; let r: string; try { r = own(f()); } catch (e) { r = (e as Error).name; } console.log(name, "|", r.length > 400 ? r.slice(0, 200) + " ... " + r.slice(-200) : r, "|", log.join(" ")); };
const words = "b z c a7 name last".split(" ");
const make = (n = words.length): any => { const o: any = {}; for (let i = 0; i < n; i++) o[i < words.length ? words[i] : "n" + i] = i; return o; };
const sources: Record<string, () => any> = { same: () => ({ b: 10, z: 11, c: 12, a7: 13, name: 14, last: 15 }), reversed: () => ({ last: 1, name: [2], a7: "3", c: null, z: undefined, b: -0 }), others: () => ({ p: 1, q: 2, r: 3 }), mixed: () => ({ p: 1, z: "z", q: { deep: 1 }, b: "b" }), numbers: () => ({ q: 1, 7: "seven", z: 2, 1: "one" }), parsed: () => JSON.parse('{"z":[1],"w":{"v":2},"b":true}'), one: () => ({ name: "n" }), none: () => ({}), added: () => { const s: any = {}; for (const k of ["y", "c", "x"]) s[k] = k; return s; }, symbol: () => ({ z: 1, [Symbol.for("s")]: 2, y: 3 }), getter: () => ({ z: 1, get y() { return "got"; }, x: 2 }) };
const targets: Record<string, () => any> = {
  added: () => make(), one: () => make(1), "no prototype": () => { const o = Object.create(null); for (const k of words) o[k] = 0; return o; }, deleted: () => { const o = make(); delete o.z; delete o.name; return o; }, "deleted, added again": () => { const o = make(); delete o.z; o.y = 1; o.z = 2; return o; }, "all deleted": () => { const o = make(); for (const k of words) delete o[k]; return o; },
  numbers: () => { const o: any = {}; for (const k of ["b", "9", "z", "1"]) o[k] = k; return o; }, "literal, more keys": () => { const o: any = { b: 1, c: 2 }; for (const k of words) o[k + k] = k; return o; }, "literal, a key deleted": () => { const o: any = { b: 1, z: 2, c: 3 }; delete o.z; return o; }, symbol: () => { const o = make(); o[Symbol.for("s")] = 1; return o; }, thirty: () => make(30),
};
for (const [t, target] of Object.entries(targets)) for (const [s, source] of Object.entries(sources)) {
  line(t + ", " + s, () => { const o = target(); const r = one(o, source()); if (r !== o) log.push("another object"); return r; });
  line(t + ", " + s + ", two", () => two(target(), source(), { z: "end", tail: 1 }));
  line(t + ", " + s + ", into a new object", () => two({}, target(), source()));
}
for (const [s, source] of Object.entries(sources)) line(s + " twice", () => { const a = source(); const r = two({}, a, a); return one(r, a); });
line("itself", () => { const o = make(); return one(o, o); }); line("itself, a plain object", () => { const o = { a: 1, b: 2 }; return two(o, o, o); });

// Keys that a store cannot simply write.
const kinds: Record<string, (o: any, k: string) => any> = {
  "read-only": (o, k) => Object.defineProperty(o, k, { value: "fixed", writable: false, enumerable: true, configurable: true }), hidden: (o, k) => Object.defineProperty(o, k, { value: "hidden", writable: true, enumerable: false, configurable: true }), fixed: (o, k) => Object.defineProperty(o, k, { value: "fixed", writable: true, enumerable: true, configurable: false }),
  setter: (o, k) => Object.defineProperty(o, k, { get: () => "got", set(v) { log.push(k + "=" + val(v) + " of " + Reflect.ownKeys(this as any).length); }, enumerable: true, configurable: true }), "getter only": (o, k) => Object.defineProperty(o, k, { get: () => "got", enumerable: true, configurable: true }),
  "setter that closes": (o, k) => Object.defineProperty(o, k, { set(v) { log.push(val(v)); Object.preventExtensions(this as any); }, enumerable: true, configurable: true }), "setter that deletes": (o, k) => Object.defineProperty(o, k, { set(v) { log.push(val(v)); delete (this as any).c; }, enumerable: true, configurable: true }),
};
const plain = { p: 1, b: 2, z: 3, c: 4, q: 5 };
for (const [n, define] of Object.entries(kinds)) for (const k of ["p", "b", "z", "q", "unrelated"]) {
  for (const [m, base] of Object.entries({ own: () => define(make(), k), "own, first defined": () => { const o = define({}, k); for (const w of words) if (w !== k) o[w] = 0; return o; }, inherited: () => Object.setPrototypeOf(make(), define({}, k)), "inherited, own key deleted": () => { const o = make(); delete o.b; delete o.z; return Object.setPrototypeOf(o, define({ other: 1 }, k)); }, "two up": () => Object.setPrototypeOf(make(), Object.create(define({}, k))) })) {
    let kept: any; line(n + " " + k + ", " + m, () => { kept = base(); return one(kept, plain); }); console.log("  after", own(kept));
  }
}
for (const [n, close] of Object.entries({ frozen: Object.freeze, sealed: Object.seal, closed: Object.preventExtensions })) for (const s of [plain, { b: 1, z: 2 }, { q: 1 }, {}]) { const o = close(make()); line(n + ", " + Object.keys(s).join(""), () => one(o, s)); console.log("  after", own(o)); }

// A setter that changes the source while it is copied: the keys that follow are read as they are then.
const changes: Record<string, (s: any) => void> = { deletes: (s) => { delete s.z; }, "deletes and adds": (s) => { delete s.z; s.z = "again"; s.more = 1; }, changes: (s) => { s.z = "changed"; s.q = ["changed"]; }, hides: (s) => { Object.defineProperty(s, "z", { enumerable: false }); }, "makes a getter": (s) => { Object.defineProperty(s, "q", { get: () => "got", enumerable: true, configurable: true }); }, "deletes all": (s) => { for (const k of Object.keys(s)) delete s[k]; } };
for (const [n, change] of Object.entries(changes)) for (const k of ["p", "b"]) for (const [m, base] of Object.entries({ own: (d: any) => Object.defineProperty(make(), k, d), inherited: (d: any) => { const o = make(); delete o[k]; return Object.setPrototypeOf(o, Object.defineProperty({}, k, d)); } })) {
  line("a setter " + n + ", " + k + ", " + m, () => { const s: any = { ...plain }; const o = base({ set(v: any) { log.push(k + "=" + val(v)); change(s); }, enumerable: true, configurable: true }); return one(o, s); });
}
// Instances whose keys are not only those of their class.
const fill = (o: any, skip = ""): any => { for (const k of words) if (k !== skip) o[k] = k; return o; };
class Point { b = 1; name = "point"; #z = 7; at() { return this.#z; } }
class Sub extends Point { last = "sub"; p = 0; }
class Watched { c = 3; set p(v: any) { log.push("p=" + val(v)); } set z(v: any) { log.push("z=" + val(v)); } get q() { return "q"; } }
class Emptied { b: any = 1; a7: any = 2; constructor() { delete (this as any).b; } }
class Refilled extends Emptied { z = "field"; p = "field"; }
class ByName { [k: string]: any; constructor() { for (const k of words) this[k] = k; delete this.c; } }
function Old(this: any) { fill(this); } Old.prototype.p = "inherited"; Object.defineProperty(Old.prototype, "r", { set(v) { log.push("r=" + val(v)); }, configurable: true });
const instances: Record<string, () => any> = {
  instance: () => fill(new Point()), "instance, a field deleted": () => { const o: any = new Point(); delete o.b; return o; }, subclass: () => fill(new Sub()), "subclass, a field deleted": () => { const o: any = new Sub(); delete o.name; o.name = "again"; return o; },
  watched: () => fill(new Watched(), "z"), "field after a delete": () => new Refilled(), "second field after a delete": () => { new Refilled(); return fill(new Refilled(), "p"); }, "keys by name": () => new ByName(), "function instance": () => new (Old as any)(),
  "class prototype below": () => fill(Object.create(Watched.prototype), "z"), "instance, plain prototype": () => Object.setPrototypeOf(fill(new Point()), { p: "inherited" }), "instance, setter prototype": () => Object.setPrototypeOf(fill(new Point()), { set q(v: any) { log.push("q=" + val(v)); } }), "instance, no prototype": () => Object.setPrototypeOf(fill(new Sub()), null),
};
const odd = { "#z": "public", b: { deep: 1 }, at: "own" };
for (const [t, target] of Object.entries(instances)) for (const [s, source] of Object.entries({ ...sources, plain: () => plain, odd: () => odd })) {
  let o: any; line(t + ", " + s, () => { o = target(); const proto = Object.getPrototypeOf(o); one(o, source()); if (Object.getPrototypeOf(o) !== proto) log.push("another prototype"); return o; });
  if (o instanceof Point) console.log("  private", Point.prototype.at.call(o), o["#z"], JSON.stringify(o).length);
  line(t + ", " + s + ", two", () => two(target(), source(), { z: "end", tail: 1 }));
}
for (const [n, close] of Object.entries({ frozen: Object.freeze, sealed: Object.seal, closed: Object.preventExtensions })) line("instance, " + n, () => one(close(fill(new Point())), plain));

line("a prototype added between", () => { const o = make(); return two(o, { get a() { Object.setPrototypeOf(o, { set q(v: any) { log.push("q=" + v); } }); return 1; } }, plain); });

// Long ones, and what the program sees when it goes on with the result.
for (const [n, m, step] of [[1000, 1000, 1], [40, 3000, 1], [3000, 1000, 3], [1500, 1500, 2]]) {
  const s: any = Object.fromEntries(Array.from({ length: m }, (_, i) => ["n" + i * step, "new " + i])); const o = make(n); one(o, s); one(o, { n8: "eight", fin: 1 }); delete o.n10; o.n10 = "back";
  let sum = 0; for (const k in o) sum = (sum * 31 + k.length + String(o[k]).length) % 1000003; console.log("long", n, m, Object.keys(o).length, sum, val(o.n8), val(o.n9), Object.keys(o).slice(-3).join(), JSON.stringify(o).length);
}
const kept: any[] = []; for (let i = 0; i < 3000; i++) { const t: any = {}; for (const w of words) t[w + (i % 3)] = [i]; kept.push(two(t, { b0: { i }, fresh: [i, i] }, { fresh: { at: i }, end: "e" + i })); }
let bad = 0; kept.forEach((k, i) => { if (k.b0.i !== i || k.fresh.at !== i || k.end !== "e" + i || k["z" + (i % 3)][0] !== i) bad++; }); console.log("kept", bad, own(kept[4]), own(kept[2999]));
