// An array changed while JSON.stringify writes it.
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
type Run = () => void;
const members: Record<string, (run: Run) => any> = {
  toJSON: (run) => ({ toJSON() { run(); return "J"; } }), "toJSON key": (run) => ({ toJSON(k: string) { run(); return { k }; } }), getter: (run) => ({ get x() { run(); return "G"; } }),
  "class instance": (run) => { class C { y = 1; toJSON() { run(); return [this.y, "C"]; } } return new C(); }, inherited: (run) => { class B { toJSON() { run(); return "inherited"; } } class D extends B { z = 1; } return new D(); }, "nested array": (run) => [1, { toJSON() { run(); return "N"; } }, "after"],
  proxy: (run) => new Proxy({ p: 1 }, { get(t, k, r) { if (k === "p") run(); return Reflect.get(t, k, r); } }), "proxy of an array": (run) => new Proxy([1, 2], { get(t, k, r) { if (k === "0") run(); return Reflect.get(t, k, r); } }),
};
const contents: Record<string, () => any[]> = { ints: () => [5, 0, 4, 1, 2], floats: () => [5.5, 0, 4.5, 1.5, 2.5], strings: () => ["a longer text", 0, "ddd", "another text", "b"], mixed: () => [5, 0, { v: 1 }, null, "text"], holes: () => [1, 0, , 3, 5], objects: () => [{ v: 1, w: "a" }, 0, { v: 2, w: "b" }, { v: 3, w: "c" }, { v: 4, w: "d" }] };
const forms: Record<string, (v: any) => any> = { plain: (v) => JSON.stringify(v), indent: (v) => JSON.stringify(v, null, 1), list: (v) => JSON.stringify(v, ["x", "v", "k", "p", "y"]), "list, indent": (v) => JSON.stringify(v, ["x", "v"], "  "), fn: (v) => JSON.stringify(v, (_k, x) => x), "in an object": (v) => JSON.stringify({ a: v, z: 1 }), "in an array": (v) => JSON.stringify([v, "z"]) };
for (const [m, member] of Object.entries(members)) for (const [c, change] of Object.entries(changes)) for (const [f, form] of Object.entries(forms)) for (const [k, make] of Object.entries(contents)) {
  if (k !== "mixed" && k !== "objects" && m !== "toJSON" && m !== "getter") continue;
  show([m, c, f, k].join(", "), () => { const a = make(); let n = 0; a[1] = member(() => { if (!n++) { change(a); churn(); } }); return form(a); });
}
for (const [c, change] of Object.entries(changes)) for (const at of [0, 1, 2]) {
  show(c + ", replacer call " + at, () => { const a: any[] = [5, "text", { v: 1 }, null, 2.5]; let n = 0; return JSON.stringify(a, (k, x) => { if (k !== "" && n++ === at) { change(a); churn(); } return x; }); });
  show(c + ", replacer call " + at + ", indent", () => { const a: any[] = [5, "text", { v: 1 }, null, 2.5]; let n = 0; return JSON.stringify(a, function (this: any, k, x) { if (k !== "" && n++ === at) { change(a); churn(); } return k === "3" ? [this === a, x] : x; }, 1); });
}
show("records with a getter", () => { const a: any[] = []; for (let i = 0; i < 6; i++) a.push({ v: i, w: "w" + i }); Object.defineProperty(a[1], "v", { get() { changes.push(a); churn(); return "g"; }, enumerable: true }); return JSON.stringify(a); });
show("arrays that grow each other", () => { const a: any[] = [1], b: any[] = [2]; let n = 0; const e = (o: any[]) => ({ toJSON() { if (n++ < 4) { changes.push(o); churn(); } return "e" + n; } }); a.push(e(b), 3, b, "a"); b.push(e(a), 4, e(a), "b"); return JSON.stringify([a, b, a]); });
show("list that changes", () => { const l: any[] = ["p", "q", "r"]; let n = 0; const s: any = new String("q"); s.toString = () => { if (!n++) { changes.push(l); churn(); } return "q"; }; l[1] = s; return JSON.stringify({ p: 1, q: 2, r: 3, z: 4, 0: "zero" }, l); });
show("array with toJSON", () => { const a: any[] = [1, 2, 3]; (a as any).toJSON = function () { changes.push(this); churn(); return this.slice(0, 5); }; return JSON.stringify([a, 1]); });
export {};
