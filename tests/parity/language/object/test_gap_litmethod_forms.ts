// LITMETHOD: getter named m, this binding, arguments, recursion, extraction.
function mkG(a: number) { return { a, get m() { const self = this; return (x: number) => x + self.a + 100; } }; }
function mkT(a: number) { return { a, k: 2, m(x: number) { return this.a * this.k + x; } }; }
function mkArgs(a: number) { return { a, m(x?: number, y?: number) { return arguments.length * 10 + (x ?? 0) + (y ?? 0) + this.a; } }; }
function mkRec(a: number) { return { a, m(n: number): number { return n <= 0 ? this.a : n + this.m(n - 1); } }; }
const g: any[] = [mkG(1), mkG(2)];
const t: any[] = [mkT(1), mkT(2)];
const ar: any[] = [mkArgs(1), mkArgs(2)];
const rc: any[] = [mkRec(1), mkRec(2)];
const r: number[] = [];
for (let i = 0; i < 4; i++) {
  r.push(g[i & 1].m(i));
  const o = t[i & 1]; r.push(o.m(i));
  const q = ar[i & 1];
  r.push(q.m()); r.push(q.m(i)); r.push(q.m(i, 1)); r.push((q as any).m(i, 1, 2));
  const w = rc[i & 1]; r.push(w.m(i + 3));
}
console.log(r.join(","));
// extracted and rebound
const e = t[0];
const f = e.m;
console.log(f.call({ a: 7, k: 3 }, 1), f.apply(t[1], [5]), f.bind(e)(9));
const h = ar[1].m;
console.log(h.call({ a: 0 }), h.call({ a: 0 }, 1, 2, 3));
