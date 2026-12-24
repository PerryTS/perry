// perry-test: run-timeout=180
// The operand's `valueOf` stores objects into the array a numeric loop is
// filling and allocates enough to collect: the loop must see the array as it
// is now, and no number may be written over a pointer the collector has not
// been told about.
function fill(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] = x * 2; }
function total(a: number[], x: any): any { let s: any = 0; for (let i = 0; i < a.length; i++) s += a[i] * x; return s; }
function nums(n: number): any[] { const a: any[] = []; for (let i = 0; i < n; i++) a.push(i + 0.5); return a; }
function show(a: any[]): string {
  let s = a.length + ":";
  for (let i = 0; i < a.length; i++) { const v = a[i]; s += (typeof v === "object" && v ? "o" + v.k : String(v)) + ","; }
  return s;
}
function churn(n: number): number { const g: any[] = []; for (let j = 0; j < n; j++) g.push({ j, t: [j] }); return g[n - 1].j; }

fill(nums(8), 3, 8); fill(nums(8), 1.5, 8); total(nums(8), 2);
for (let round = 0; round < 6; round++) {
  const a = nums(8); let c = 0;
  const x = { valueOf() { c++; if (c === 2) { for (let j = 3; j < 8; j++) a[j] = { k: j, p: { q: j } }; churn(200000); } if (c === 5) churn(60000); return c; } };
  fill(a, x, 8);
  console.log("fill", c, show(a));
  const b = nums(8); let d = 0;
  const y = { valueOf() { d++; if (d === 2) { for (let j = 3; j < 8; j++) b[j] = { k: j, valueOf() { return j; } }; churn(200000); } return 1; } };
  console.log("total", total(b, y), d, show(b));
}
// A large window, replaced while the loop runs.
const big = nums(5000); let e = 0;
const z = { valueOf() { e++; if (e === 10) { big.length = 10; churn(100000); } if (e === 20) for (let j = 0; j < 20; j++) big[j] = { k: j }; return 1; } };
fill(big, z, 5000);
console.log("big", e, big.length, big[0], big[19], big[4999]);
// `===` converts nothing, but two long concatenations may have to be joined
// before they can be compared: the array is read before and after.
function ropeLen(a: number[], p: any, q: any): number {
  let s = 0;
  for (let i = 0; i < a.length; i++) { const u = a[i]; if (p === q) s += u + a[i]; else s -= a[i]; }
  return s;
}
function ropeRange(a: any[], p: any, q: any, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i] * (p === q ? 1 : 2) + a[i]; return s; }
function ropeStore(a: any[], p: any, q: any, n: number): void { for (let i = 0; i < n; i++) a[i] = p !== q ? a[i] : a[i] + 1; }
function rope(seed: string, n: number, last: string): any { let r: any = seed; for (let i = 0; i < n; i++) r = r + (seed + i + "-" + seed); return r + last; }
for (const last of ["x", "y"]) {
  let eq = 0, range = 0, kept = 0;
  for (let round = 0; round < 40; round++) {
    const a = nums(16);
    eq += ropeLen(a, rope("left" + round, 3000, "x"), rope("left" + round, 3000, last));
    range += ropeRange(a, rope("mid" + round, 3000, "x"), rope("mid" + round, 3000, last), 16);
    ropeStore(a, rope("right" + round, 3000, "x"), rope("right" + round, 3000, last), 16);
    for (let i = 0; i < 16; i++) kept += a[i];
  }
  console.log("ropes", last, eq, range, kept);
}
