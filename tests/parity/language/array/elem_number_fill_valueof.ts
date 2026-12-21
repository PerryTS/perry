// A coercion in the value of a counted fill that changes the array being filled.
class Rec { v: number; constructor(v: number) { this.v = v; } }
let junk: any = null;
function churn(n: number): void { for (let i = 0; i < n; i++) junk = { i, p: i % 50 ? junk : null }; }
function kinds(a: any[]): string {
  let s = a.length + ":";
  for (let i = 0; i < a.length; i++) s += !(i in a) ? " hole" : a[i] instanceof Rec ? " R" + a[i].v : " " + String(a[i]);
  return s;
}
// x is an object: x * 2 runs valueOf, which stores an object into the window.
function fillObj(n: number): any[] {
  const a = new Array(n);
  let k = 0;
  const x: any = { valueOf() { k++; if (k === 3) { a[5] = new Rec(5); a[1] = new Rec(1); } return k; } };
  for (let j = 0; j < n; j++) a[j] = x * 2;
  churn(50000);
  return a;
}
console.log(kinds(fillObj(8)));
// valueOf stores above the counter, and the loop leaves it there.
function fillSkip(n: number, m: number): any[] {
  const a = new Array(n);
  let k = 0;
  const x: any = { valueOf() { k++; if (k === 2) a[n - 1] = new Rec(7); return k; } };
  for (let j = 0; j < m; j++) a[j] = x + 1;
  churn(50000);
  return a;
}
console.log(kinds(fillSkip(8, 5)), kinds(fillSkip(8, 8)));
// valueOf shortens the array.
function fillCut(n: number): any[] {
  const a = new Array(n);
  let k = 0;
  const x: any = { valueOf() { k++; if (k === 3) a.length = 1; return k; } };
  for (let j = 0; j < n; j++) a[j] = x * 2;
  churn(50000);
  return a;
}
console.log(kinds(fillCut(8)));
// Module-level names, an alias, and a collection inside valueOf.
const g = new Array(400);
const h = g;
let calls = 0;
const y: any = { valueOf() { calls++; if (calls % 7 === 0) { h[calls % 400] = new Rec(calls); churn(2000); } return calls; } };
for (let j = 0; j < 400; j++) g[j] = y - 1;
churn(50000);
let s = 0, r = 0;
for (let j = 0; j < 400; j++) { if (h[j] instanceof Rec) { r++; s += h[j].v; } else s += h[j]; }
console.log(s, r, calls);
