// JSON.stringify with an indent, a replacer or a list of keys reads each element when it reaches it.
const count = (t: string) => { const nulls = t.split("null").length - 1, sevens = t.split("7").length - 1; return [t.length, nulls, sevens, t.slice(0, 20).replace(/\s/g, "")].join(" "); };
const make: Record<string, (n: number) => any[]> = {
  "new Array": (n) => { const a: any[] = new Array(n); a[1] = 7; return a; }, "length set": (n) => { const a: any[] = [7, 7]; a.length = n; return a; }, "far store": (n) => { const a: any[] = [7]; a[n - 1] = 7; return a; },
  "grown, then longer": (n) => { const a: any[] = []; for (let i = 0; i < 40; i++) a.push(7); a.length = n; return a; }, "holes at the end": (n) => { const a: any[] = new Array(n); for (let i = 0; i < 9; i++) a[i] = 7; return a; }, shortened: (n) => { const a: any[] = new Array(n * 2); a[1] = 7; a.length = n; return a; }, empty: (n) => new Array(n),
};
const forms: Record<string, (a: any[]) => string> = { plain: (a) => JSON.stringify(a), indent: (a) => JSON.stringify(a, null, 1), list: (a) => JSON.stringify(a, ["x"]), "list, indent": (a) => JSON.stringify(a, ["x"], 1), fn: (a) => JSON.stringify(a, (_k, v) => v), "in an object": (a) => JSON.stringify({ x: a }, ["x"]) };
for (const [n, makers] of [[3, Object.keys(make)], [1000, Object.keys(make)], [1000000, ["new Array"]]] as Array<[number, string[]]>)
  for (const m of makers) for (const [f, form] of Object.entries(forms)) console.log(n, m, f, count(form(make[m](n))));
for (const n of [3, 1000, 1000000]) { const list: any[] = ["q"]; list.length = n; console.log(n, "as the list", JSON.stringify({ p: 1, q: 2, null: 3, undefined: 4, 0: 5 }, list)); }
// An array of 64 elements changed by toJSON or by the replacer.
const changes: Record<string, (a: any[]) => void> = {
  shorter: (a) => { a.length = 20; }, longer: (a) => { for (let i = 0; i < 300; i++) a.push(7); },
  accessor: (a) => { Object.defineProperty(a, 50, { get: () => "read", enumerable: true, configurable: true }); },
  "shorter, own prototype": (a) => { a.length = 20; Object.setPrototypeOf(a, Object.create(Array.prototype, { 40: { value: "inherited" } })); }, "shorter, getter on the own prototype": (a) => { a.length = 20; Object.setPrototypeOf(a, Object.create(Array.prototype, { 40: { get() { return "inherited " + this.length; } } })); },
};
const changed: Record<string, (a: any[], run: () => void) => string> = {
  "toJSON, indent": (a, run) => { a[3] = { toJSON() { run(); return 7; } }; return JSON.stringify(a, null, 1); }, "toJSON, list": (a, run) => { a[3] = { toJSON() { run(); return 7; } }; return JSON.stringify(a, ["x"]); }, "toJSON, fn": (a, run) => { a[3] = { toJSON() { run(); return 7; } }; return JSON.stringify(a, (_k, v) => v); },
  fn: (a, run) => JSON.stringify(a, (k, v) => { if (k === "3") run(); return v; }), "fn, indent": (a, run) => JSON.stringify(a, (k, v) => { if (k === "3") run(); return v; }, "-"),
};
for (const [c, change] of Object.entries(changes)) for (const [f, form] of Object.entries(changed)) { const a: any[] = []; for (let i = 0; i < 64; i++) a.push(i % 3 ? 7 : { x: i }); const t = form(a, () => change(a)); console.log(c, f, t.length, t.replace(/\s/g, "")); }
export {};
