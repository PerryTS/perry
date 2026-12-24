// An array changed by the conversion of one of its elements while it is joined.
const show = (n: string, f: () => any) => { try { console.log(n, JSON.stringify(f())); } catch (e: any) { console.log(n, e.name, e.message); } };
const churn = () => { const m: any[] = []; for (let i = 0; i < 20000; i++) m.push({ i }); return m.length; };
type Change = (a: any[]) => void;
const make = (change: Change, rest: any[]) => { const a: any[] = [1]; let ran = false; const run = () => { if (!ran) { ran = true; change(a); churn(); } return "x"; }; a.push({ toString: run, toLocaleString: run }, ...rest); return a; };
const changes: Record<string, Change> = {
  push: (a) => { for (let i = 0; i < 200; i++) a.push(i); },
  unshift: (a) => { a.unshift(...new Array(300).fill(7)); },
  "unshift strings": (a) => { a.unshift(...new Array(300).fill("a longer text")); },
  splice: (a) => { a.splice(1, 3); },
  "splice in": (a) => { a.splice(2, 1, ..."abcdefghijklmnopqrstuvwxyz".repeat(9)); },
  "length 0": (a) => { a.length = 0; },
  "length 3": (a) => { a.length = 3; },
  "length 0, push": (a) => { a.length = 0; for (let i = 0; i < 100; i++) a.push("n" + i); },
  pop: (a) => { a.pop(); a.pop(); },
  shift: (a) => { a.shift(); },
  sort: (a) => { a.sort((x, y) => (typeof x < typeof y ? -1 : 1)); },
  reverse: (a) => { a.reverse(); },
  store: (a) => { a[2] = "changed text"; a[3] = { toString: () => "later" }; },
  delete: (a) => { delete a[2]; },
  far: (a) => { a[5000000] = 1; },
  getter: (a) => { Object.defineProperty(a, 2, { get: () => "from a getter" }); },
  "getter, then grown": (a) => { Object.defineProperty(a, 3, { get() { this.push("p"); return this.length; } }); for (let i = 0; i < 100; i++) a.push(i); },
  "own prototype": (a) => { delete a[2]; Object.setPrototypeOf(a, Object.create(Array.prototype, { 2: { value: "inherited" } })); },
  "own prototype, shorter": (a) => { a.length = 2; Object.setPrototypeOf(a, Object.create(Array.prototype, { 4: { value: "inherited" } })); },
  freeze: (a) => { Object.freeze(a); },
};
const rests: Record<string, any[]> = { mixed: [5, "text", { v: 1 }], numbers: [1.5, 2, 3], strings: ["one long string", "two", "three"], nested: [[1, 2], [3, [4]], null] };
for (const [r, rest] of Object.entries(rests)) for (const [c, change] of Object.entries(changes)) {
  const n = r + ", " + c;
  show(n + " join", () => make(change, rest).join());
  show(n + " join text", () => make(change, rest).join("--"));
  show(n + " String", () => String(make(change, rest)));
  show(n + " template", () => `${make(change, rest)}`);
  show(n + " toLocaleString", () => make(change, rest).toLocaleString());
  show(n + " call", () => Array.prototype.join.call(make(change, rest), ";"));
}
show("each element changes it", () => { const a: any[] = []; for (let i = 0; i < 6; i++) a.push({ toString() { a.push(i); churn(); return "e" + i + "/" + a.length; } }); return [a.join(), a.length]; });
show("the array is replaced", () => { let a: any[] = [1, { toString() { a = [9, 9, 9]; return "x"; } }, 3]; return [a.join(), a]; });
show("throws", () => { const a: any[] = [1, { toString() { a.push(1); throw new RangeError("stop"); } }, 3]; try { a.join(); } catch (e: any) { return [e.message, a.length]; } });
show("symbol after a change", () => { const a = make((x) => { x[3] = Symbol("s"); }, [1, 2]); return a.join(); });
show("separator changes it", () => { const a: any[] = [1, 2, 3, "four"]; return a.join({ toString() { a.length = 2; a.push("p", "q", "r"); return "+"; } } as any); });
show("separator shortens it", () => { const a: any[] = [1, 2, 3, "four"]; return a.join({ toString() { a.length = 1; return "+"; } } as any); });
show("proxy", () => { const log: string[] = []; const t: any[] = [1, { toString() { p.push("n"); p[2] = "changed"; return "x"; } }, 5, 6]; const p: any[] = new Proxy(t, { get(o, k, v) { log.push(String(k)); return Reflect.get(o, k, v); } }); return [p.join(), log.filter((k) => /^\d+$/.test(k))]; });
show("subclass", () => { class S extends Array { } const s: any[] = new S(); s.push(1, { toString() { for (let i = 0; i < 99; i++) s.push(i); s[2] = "changed"; return "x"; } }, 5, "text"); return s.join(); });
show("array-like", () => { const o: any = { length: 4, 0: "a", 1: { toString() { o[2] = "changed"; delete o[3]; o.length = 9; return "x"; } }, 2: "c", 3: "d" }; return Array.prototype.join.call(o); });
for (const how of ["shorter", "longer", "transferred"]) show("typed array, buffer " + how, () => { const b: any = new (ArrayBuffer as any)(4, { maxByteLength: 8 }); const u = new Uint8Array(b); u.set([1, 2, 3, 4]); return u.join({ toString() { if (how === "shorter") b.resize(2); else if (how === "longer") b.resize(8); else b.transfer(); return "+"; } } as any); });
show("typed array inside", () => { const b: any = new (ArrayBuffer as any)(4, { maxByteLength: 8 }); const u = new Uint8Array(b); u.set([1, 2, 3, 4]); return [{ toString() { b.resize(2); return "x"; } }, u, 7].join(";"); });
export {};
