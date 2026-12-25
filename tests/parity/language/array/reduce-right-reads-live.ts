// An array changed by the callback of reduceRight.
const churn = () => { const m: any[] = []; for (let i = 0; i < 3000; i++) m.push({ i, s: "k" + i }); return m.length; };
type Change = (a: any[]) => void;
const changes: Record<string, Change> = {
  push: (a) => { for (let i = 0; i < 200; i++) a.push(i); },
  unshift: (a) => { a.unshift(...new Array(120).fill("u")); },
  "length 0": (a) => { a.length = 0; },
  "length 2": (a) => { a.length = 2; },
  refill: (a) => { a.length = 0; for (let i = 0; i < 100; i++) a.push("n" + i); },
  splice: (a) => { a.splice(1, 2); },
  shift: (a) => { a.shift(); },
  sort: (a) => { a.sort((x, y) => (typeof x < typeof y ? -1 : 1)); },
  store: (a) => { a[2] = "changed text"; a[0] = "first"; a[3] = { o: 1 }; },
  delete: (a) => { delete a[2]; delete a[0]; },
  far: (a) => { a[5000000] = 1; },
  getter: (a) => { Object.defineProperty(a, 2, { get: () => "from a getter", enumerable: true, configurable: true }); Object.defineProperty(a, 0, { get: () => "first getter", enumerable: true, configurable: true }); },
  "own prototype": (a) => { a.length = 3; delete a[0]; Object.setPrototypeOf(a, Object.create(Array.prototype, { 0: { value: "inherited 0" }, 4: { value: "inherited 4" } })); },
  freeze: (a) => { Object.freeze(a); },
};
const show = (n: string, f: () => any) => { let r; try { r = JSON.stringify(f()) ?? "undefined"; } catch (e: any) { r = e.name; } console.log(n, r.length > 300 ? r.slice(0, 200) + "#" + r.length : r); };
const contents: Record<string, () => any[]> = { ints: () => [5, 3, 4, 1, 2], floats: () => [5.5, 3.5, 4.5, 1.5, 2.5], strings: () => ["a longer text", "ccc", "d", "another text", "b"], mixed: () => [5, "text", { v: 1 }, null, 2.5], holes: () => [1, , 3, , 5] };
for (const [c, change] of Object.entries(changes)) for (const [k, make] of Object.entries(contents)) for (const at of [0, 1, 2]) {
  show(c + ", " + k + ", call " + at, () => { const a = make(), seen: any[] = []; let n = 0; const r = a.reduceRight((s: number, v, i, all) => { if (n++ === at) { change(a); churn(); } seen.push(i, v, all === a); return s + 1; }, 0); return [r, seen]; });
}
for (const [c, change] of Object.entries(changes)) show(c + ", no start value", () => { const a: any[] = [5, "text", 4, , 2], seen: any[] = []; let n = 0; const r = a.reduceRight((s: any, v, i) => { if (!n++) { change(a); churn(); } seen.push(i, v); return s; }); return [r, seen]; });
show("a getter grows it", () => { const a: any[] = [1, 2, 3, 4, 5]; Object.defineProperty(a, 3, { get() { changes.push(a); churn(); return "g"; } }); return a.reduceRight((s: any[], v) => { s.push(v); return s; }, []); });
show("the start value from a getter", () => { const a: any[] = [1, 2, 3]; Object.defineProperty(a, 2, { get() { changes.push(a); churn(); return "g"; }, configurable: true }); return a.reduceRight((s: any, v) => [s, v]); });
export {};
