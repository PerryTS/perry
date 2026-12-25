// An array changed while flat reads it: by a getter in a nested array, or by the conversion of the depth.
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
  "own prototype": (a) => { a.length = 3; delete a[0]; delete a[1]; Object.setPrototypeOf(a, Object.create(Array.prototype, { 0: { value: "inherited 0" }, 1: { value: "inherited 1" } })); },
  freeze: (a) => { Object.freeze(a); },
};
const show = (n: string, f: () => any) => { let r; try { r = JSON.stringify(f()) ?? "undefined"; } catch (e: any) { r = e.name; } console.log(n, r.length > 300 ? r.slice(0, 200) + "#" + r.length : r); };
const contents: Record<string, () => any[]> = { ints: () => [5, 0, 4, 1, 2], strings: () => ["a longer text", 0, "d", "another text", "b"], mixed: () => [5, 0, { v: 1 }, null, 2.5], holes: () => [1, 0, , 3, 5], nested: () => [[1, 2], 0, [3, [4, [5]]], ["x"], [6]] };
const depth = (run: () => void, v: any): any => ({ valueOf() { run(); return v; } });
for (const [c, change] of Object.entries(changes)) for (const [k, make] of Object.entries(contents)) {
  const n = c + ", " + k;
  show(n + ", getter", () => { const a = make(), inner: any[] = [1, 2]; Object.defineProperty(inner, 0, { get() { change(a); churn(); return "g"; } }); a[1] = inner; return a.flat(); });
  show(n + ", getter, two levels", () => { const a = make(), inner: any[] = [1, [2, [3]]]; Object.defineProperty(inner, 0, { get() { change(a); churn(); return "g"; } }); a[1] = [inner, "after"]; return a.flat(2); });
  if (c !== "splice") show(n + ", the nested array", () => { const a = make(), inner: any[] = [1, 2, 3, "four", 5]; let n = 0; Object.defineProperty(inner, 1, { get() { if (!n++) { change(inner); churn(); } return "g"; }, configurable: true }); a[1] = inner; return a.flat(); });
  if (c !== "push" && c !== "unshift" && c !== "refill") for (const d of [0, 1, 2, Infinity, "1"]) show(n + ", depth " + d, () => { const a = make(); return a.flat(depth(() => { change(a); churn(); }, d)); });
  if (c !== "push" && c !== "unshift" && c !== "refill") show(n + ", call", () => { const a = make(); return Array.prototype.flat.call(a, depth(() => { change(a); churn(); }, 1)); });
}
show("array-like", () => { const o: any = { length: 3, 0: [1], 1: [2], 2: [3], 3: [4] }; return Array.prototype.flat.call(o, depth(() => { o.length = 4; o[1] = "changed"; }, 1)); });
show("subclass", () => { class S extends Array { } const s: any = new S(); s.push([1], [2, [3]], 4); const r = s.flat(depth(() => { changes.push(s); churn(); }, 2)); return [r, r instanceof S]; });
show("depth that throws", () => [1, [2]].flat({ valueOf() { throw new RangeError("stop"); } } as any));
show("a long presized array", () => { const a: any[] = new Array(1200000); a[1] = [7]; a[1199999] = 8; return a.flat(); });
export {};
