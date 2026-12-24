// The module body's view of its only store, in a loop with a function that resolves its own array once; both arrays go through one parameter.
export {};
function through(a: Float64Array): number { let s = 0; for (let r = 0; r < 2; r++) for (let i = 0; i < 100; i++) { a[i] = a[i] + 1; s += a[i]; } return s; }
function own(n: number): number { const c = new Float64Array(100); let s = 0; for (let i = 0; i < 100; i++) c[i] = i + n; for (let i = 0; i < 100; i++) s += c[i]; return s + through(c); }
await null;
const f = new Float64Array(100);
let s = 0;
for (let r = 0; r < 20; r++) {
  for (let i = 0; i < 100; i++) f[i] = f[i] + r;
  s += through(f) + own(r);
  const churn: number[][] = []; for (let i = 0; i < 200; i++) churn.push([i, r]);
  for (let i = 0; i < 100; i++) s += f[i];
  s += churn.length;
}
console.log(s, f[0], f[99]);
await null;
console.log(through(f), f[5]);
