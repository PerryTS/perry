// Objects stored through another name of the array a counted loop fills.
class Rec { v: number; constructor(v: number) { this.v = v; } }
let junk: any = null;
function churn(n: number): void { for (let i = 0; i < n; i++) junk = { i, p: i % 50 ? junk : null, t: [i] }; }
function both(a: any[], b: any[], n: number): void { for (let j = 0; j < n; j++) { a[j] = j * 0.5; b[n - 1 - j] = new Rec(j); } }
function next(a: any[], b: any[], n: number): void { for (let j = 0; j < n - 1; j++) { a[j] = j + 0.5; b[j + 1] = new Rec(j); } }
function copy(a: any[], b: any[], n: number): void { for (let j = 0; j < n; j++) a[j] = b[j]; }
function sum(a: any[]): number { let s = 0; for (let i = 0; i < a.length; i++) { const x = a[i]; s += x instanceof Rec ? x.v * 1000 : x === undefined ? 0.125 : x; } return s; }
const held: any[] = [];
for (let r = 0; r < 300; r++) {
  const n = 100 + (r % 9);
  const a = new Array(n);
  both(a, a, n); held.push(a);
  const c = new Array(n); next(c, c, n); held.push(c);
  const d = new Array(n); copy(d, a, n); held.push(d);
  for (let j = 0; j < n; j++) d[j] = j;
  next(d, d, n);
  churn(2000);
}
let t = 0; for (const a of held) t += sum(a);
console.log(t, held.length);
