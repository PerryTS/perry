// Several evaluations of one class alive at the same time, called later.
const show = (v: any) => JSON.stringify(v);
const kept: any[] = [];
function outer(n: number) {
  for (let i = 0; i < 3; i++) {
    class C { get() { return [n, i, late, count]; } up() { count++; return this; } static s() { return late; } }
    const late = { n, i }; let count = n * 10 + i;
    kept.push({ C, c: new C(), read: () => count, write: (v: number) => { count = v; } });
  }
}
outer(1); outer(2);
const all = () => kept.map((k) => show([k.c.get(), new k.C().get(), k.C.s(), k.read()])).join("\n");
console.log(all());
kept[0].c.up(); kept[1].write(100); kept[3].c.up().up(); kept[5].C.prototype.up.call(kept[5].c);
console.log("changed\n" + all());
console.log(new Set(kept.map((k) => k.C)).size, kept.map((k) => k.c instanceof k.C && !(k.c instanceof kept[(kept.indexOf(k) + 1) % 6].C)));
// The block runs again while an older evaluation is alive.
function again() { const r: any[] = []; let n = 0; while (n < 3) { n++; { class C { get() { return [v, w]; } set(x: number) { v = x; } } let v = n; const w = [n]; r.push(new C()); if (n === 2) r[0].set(50); } } return r.map((c) => c.get()); }
console.log(show(again()), show(again()));
// Recursion: every level has its own.
function deep(d: number): any[] { class C { get() { return [d, a]; } } const below = d ? deep(d - 1) : []; const a = "a" + d; return [new C(), ...below]; }
const levels = deep(4); console.log(show(levels.map((c) => c.get())));
// Only the class object, an instance or a method reaches the cell.
function only(n: number) { class C { get() { return text; } arrow = () => text; static s() { return text; } } const text = "text " + "x".repeat(n) + n; return n % 3 === 0 ? { c: C } : n % 3 === 1 ? { i: new C() } : { a: new C().arrow, s: C.s }; }
const held: any[] = []; for (let n = 0; n < 60; n++) held.push(only(n));
let junk: any[] = []; for (let i = 0; i < 200000; i++) { junk.push({ i, s: "j" + i }); if (junk.length > 1000) junk = []; }
(globalThis as any).gc?.();
let good = 0; for (let n = 0; n < 60; n++) { const want = "text " + "x".repeat(n) + n; const h = held[n]; const got = h.c ? [new h.c().get(), h.c.s(), new h.c().arrow()] : h.i ? [h.i.get(), h.i.arrow()] : [h.a(), h.s()]; if (got.every((g: any) => g === want)) good++; }
console.log("held", good);
// Written after a collection.
function counter() { class C { next() { return ++state.n; } swap(v: any) { state = v; } } let state: any = { n: 0 }; return new C(); }
const cs = Array.from({ length: 20 }, counter); for (let r = 0; r < 5; r++) { for (const c of cs) c.next(); for (let i = 0; i < 30000; i++) junk = [i, { i }]; if (r === 2) cs[3].swap({ n: 100 }); } console.log(cs.map((c) => c.next()).join());
// Called asynchronously, after the function returned.
async function job(n: number) { class C { async get() { await null; return [a, b]; } } const a = [n]; await null; let b = n; const c = new C(); b += 1; return c; }
(async () => { const js = await Promise.all([1, 2, 3].map(job)); console.log("async", show(await Promise.all(js.map((c) => c.get())))); })();
setTimeout(() => console.log("later\n" + all()), 5);
export {};
