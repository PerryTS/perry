// A getter or setter that runs inside push, unshift, shift or splice changes the array.
const name = (x: any) => x === undefined ? "u" : typeof x === "object" ? String(x && x.k) : typeof x + ":" + String(x);
const churn = () => { let t: any[] = []; for (let i = 0; i < 20000; i++) { t = [i, { k: "z" + i }, t.length]; } return t.length; };
const make = (n: number) => { const a: any[] = []; for (let i = 0; i < n; i++) a.push({ k: "e" + i }); return a; };
const more = (a: any[], n: number) => { for (let i = 0; i < n; i++) a.push({ k: "x" + i }); };
const look = (n: string, a: any[]) => {
  churn(); const s: any[] = []; for (let i = 0; i < 40; i++) s.push(name(a[i])); console.log(n, "index", a.length, s.join(","));
  a.length = 40; console.log(n, "longer", Array.from(a).map(name).join(","));
};
{
  for (const ins of [0, 1, 3]) { const a = make(5); const items: any[] = []; for (let i = 0; i < ins; i++) items.push({ k: "n" + i });
    a.splice({ valueOf() { more(a, 30); return 1; } } as any, 0, ...items); look("splice " + ins, a); }
  { const a = make(5); a.splice(1, { valueOf() { more(a, 30); return 1; } } as any, { k: "n" }); look("splice count", a); }
}
{
  const a = make(4); const p: any = Object.create(Array.prototype, { 4: { configurable: true, get() { return { k: "p" }; }, set(_v: any) {
    Object.setPrototypeOf(a, Array.prototype); a[4] = { k: "S" }; more(a, 30); } } });
  Object.setPrototypeOf(a, p); a.push({ k: "n" }); look("push", a);
}
{
  const a = make(60), s: string[] = []; const p: any = Object.create(Array.prototype, { 4: { configurable: true, set(_v: any) { Object.setPrototypeOf(a, Array.prototype); a[4] = { k: "S" }; more(a, 60); } } });
  a.forEach((x) => { s.push(name(x)); if (s.length === 1) { a.length = 4; Object.setPrototypeOf(a, p); a.push({ k: "n" }); } if (s.length === 3) churn(); });
  console.log("push in forEach", a.length, s.length, s.join(","));
}
// unshift and shift: index 4 is read through a getter that makes the array plain and longer.
for (const op of ["unshift", "shift"]) for (const extra of [1, 10, 100]) {
  const a = make(8); delete a[4]; let first = true;
  const p: any = Object.create(Array.prototype, { 4: { configurable: true, get() {
    if (first) { first = false; Object.setPrototypeOf(a, Array.prototype); a[4] = { k: "E" }; more(a, extra); } return { k: "G" }; } } });
  Object.setPrototypeOf(a, p); if (op === "shift") a.shift(); else a.unshift({ k: "n" }); look(op + " " + extra, a);
}
// An index getter on the array's own prototype, read by splice.
{ const a = make(6); delete a[4]; const p: any = Object.create(Array.prototype, { 4: { configurable: true, get() { return { k: "G" }; }, set(v: any) { console.log("set", name(v)); } } });
  Object.setPrototypeOf(a, p); console.log(a.splice(3, 2, { k: "n" }).map(name).join(","), a.length, name(a[3]), name(a[4])); }
// A read-only element in the way of splice's moves: the strict Set throws there.
{ const a: any[] = [1, 2, 3]; Object.defineProperty(a, 5, { value: 42, writable: false, enumerable: true, configurable: true }); a[3] = 0; a[4] = 0;
  for (const run of [() => a.splice(0, 0, 7, 8, 9), () => a.splice(0, 1), () => a.splice(4, 1, 5)]) {
    try { console.log(JSON.stringify(run())); } catch (e: any) { console.log(e.name, e.message); } console.log(a.length, JSON.stringify(a)); } }
// splice reads its length before start and deleteCount are converted.
for (const [name, change] of [["shorter", (a: any[]) => { a.length = 2; }], ["empty", (a: any[]) => { a.length = 0; }], ["longer", (a: any[]) => { for (let i = 0; i < 40; i++) a.push("n" + i); }], ["same", (a: any[]) => { a[1] = "x"; }]] as [string, (a: any[]) => void][]) {
  const by = (a: any[], v: number): any => ({ valueOf() { change(a); return v; } });
  const forms: Record<string, (a: any[]) => any> = { start: (a) => a.splice(by(a, 1), 2), "start only": (a) => a.splice(by(a, -3)), count: (a) => a.splice(1, by(a, 2)), "count, items": (a) => a.splice(1, by(a, 1), "i", "j", "k"), "start, items": (a) => a.splice(by(a, 4), 0, "i", "j"), dynamic: (a) => (a as any)["spl" + "ice"](by(a, 1), 2, "d") };
  for (const [form, f] of Object.entries(forms)) { const a: any[] = [0, 1, 2, 3, 4, 5]; const r = f(a); console.log(name, form, JSON.stringify(r), r.length, a.length, JSON.stringify(a)); }
}
export {};
