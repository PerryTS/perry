// A numeric array loop whose operand is an object at run time: every
// `valueOf` / `toString` / `Symbol.toPrimitive` it has is program code that
// runs between two element accesses, and may freeze, shorten or refill the
// very array the loop walks.
type Act = (a: any[], c: number) => void;

function nums(n: number): any[] { const a: any[] = []; for (let i = 0; i < n; i++) a.push(i + 0.5); return a; }
function show(a: any[]): string {
  let s = a.length + ":";
  for (let i = 0; i < a.length; i++) { const v = a[i]; s += (typeof v === "object" && v ? "o" + v.k : String(v)) + ","; }
  return s;
}

// --- stores, bound by a local ---
function mul(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] = x * 2; }
function typedMul(a: number[], x: number, n: number): void { for (let i = 0; i < n; i++) a[i] = x * 2; }
function add(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] = a[i] + x; }
function compound(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] += x; }
function compoundMul(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] *= x; }
function neg(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] = -x; }
function bits(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] = x | 0; }
function coerce(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] = +x; }
function math(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] = Math.floor(x); }
function mathMax(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] = Math.max(x, a[i]); }
function cond(a: any[], x: any, n: number): void { for (let i = 0; i < n; i++) a[i] = x > 2 ? 1 : 2; }
function offset(a: any[], x: any, n: number): void { for (let i = 1; i < n; i++) a[i] = a[i - 1] * x; }
// --- stores, bound by the length ---
function lenMul(a: number[], x: any): void { for (let i = 0; i < a.length; i++) a[i] = x * 2; }
function lenTyped(a: number[], x: number): void { for (let i = 0; i < a.length; i++) a[i] = a[i] * x; }
// --- several statements, masked index ---
function dense(a: any[], x: any, n: number): number { let s = 0; for (let i = 0; i < n; i++) { a[i] = a[i] + 1; s += a[i] * x; } return s; }
function masked(a: any[], x: any, n: number): number { let s = 0; for (let i = 0; i < n; i++) { const v = a[i & 7]; s += v * x; } return s; }
// --- reads: an element read after the coercion relies on the guard too ---
function sum(a: any[], x: any, n: number): any { let s = 0; for (let i = 0; i < n; i++) s = s + x * a[i]; return s; }
function sumAfter(a: any[], x: any, n: number): any { let s = 0; for (let i = 0; i < n; i++) s = s + (x * 1) * a[i]; return s; }
function lenSum(a: number[], x: any): any { let s = 0; for (let i = 0; i < a.length; i++) s += a[i] * x; return s; }
function lenSumTyped(a: number[], x: number): any { let s = 0; for (let i = 0; i < a.length; i++) s += a[i] * x; return s; }
function lenCount(a: number[], x: any): number { let c = 0; for (let i = 0; i < a.length; i++) { if (a[i] < x) c++; } return c; }
function looseEq(a: number[], x: any): number { let c = 0; for (let i = 0; i < a.length; i++) { if (a[i] == x) c++; } return c; }
function lenReturn(a: number[], x: any): any { for (let i = 0; i < a.length; i++) { if (a[i] > 6) return x * 1 + a[i]; } return -1; }
function update(a: number[], x: any): any { let s = 0; for (let i = 0; i < a.length; i++) { x++; s += a[i]; } return s; }
function acc(a: any[], s: any, n: number): any { for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function accSub(a: any[], s: any, n: number): any { for (let i = 0; i < n; i++) s = s - a[i]; return s; }
function literal(a: number[], x: any): number { let s = 0; for (let i = 0; i < a.length; i++) { const t = [a[i], i]; s += t[0] + t[1]; } return s; }
// --- strings: `+` makes a heap value ---
function tmpl(a: number[], x: any): string { let s = ""; for (let i = 0; i < a.length; i++) s += `${x}${a[i]};`; return s; }
function strAcc(a: any[], s: any, n: number): any { for (let i = 0; i < n; i++) s = s + a[i]; return s; }

const fns: [string, (a: any[], x: any) => any][] = [
  ["mul", (a, x) => mul(a, x, 8)], ["typedMul", (a, x) => typedMul(a, x, 8)], ["add", (a, x) => add(a, x, 8)],
  ["compound", (a, x) => compound(a, x, 8)], ["compoundMul", (a, x) => compoundMul(a, x, 8)],
  ["neg", (a, x) => neg(a, x, 8)], ["bits", (a, x) => bits(a, x, 8)], ["coerce", (a, x) => coerce(a, x, 8)],
  ["math", (a, x) => math(a, x, 8)], ["mathMax", (a, x) => mathMax(a, x, 8)], ["cond", (a, x) => cond(a, x, 8)],
  ["offset", (a, x) => offset(a, x, 8)], ["lenMul", lenMul], ["lenTyped", lenTyped],
  ["dense", (a, x) => dense(a, x, 8)], ["masked", (a, x) => masked(a, x, 8)],
  ["sum", (a, x) => sum(a, x, 8)], ["sumAfter", (a, x) => sumAfter(a, x, 8)], ["lenSum", lenSum], ["lenSumTyped", lenSumTyped],
  ["lenCount", lenCount], ["looseEq", looseEq], ["lenReturn", lenReturn], ["update", update],
  ["acc", (a, x) => acc(a, x, 8)], ["accSub", (a, x) => accSub(a, x, 8)], ["literal", literal], ["tmpl", tmpl],
  ["strAcc", (a, x) => strAcc(a, x, 8)],
];
const acts: [string, Act][] = [
  ["freeze", (a, c) => { if (c === 3) Object.freeze(a); }],
  ["short", (a, c) => { if (c === 3) a.length = 2; }],
  ["grow", (a, c) => { if (c === 2) { for (let j = 0; j < 100; j++) a.push(j); a.length = 8; } }],
  ["obj", (a, c) => { if (c === 2) a[6] = { k: 7, valueOf() { return 70; } }; }],
  ["str", (a, c) => { if (c === 2) a[5] = "str"; }],
  ["setter", (a, c) => { if (c === 3) Object.defineProperty(a, 5, { get() { return 99; }, set(v) {}, configurable: true }); }],
];
// Numbers first, so every loop has run its ordinary case.
for (const [name, f] of fns) { const a = nums(8); console.log(name, "number", String(f(a, 3)), show(a)); }
for (const [an, act] of acts) for (const [name, f] of fns) {
  const a = nums(8); let c = 0;
  const x = { valueOf() { c++; act(a, c); return c; } };
  let r = ""; try { r = String(f(a, x)); } catch (e) { r = (e as Error).constructor.name; }
  console.log(name, an, r, c, show(a));
}
// The other two conversions.
{
  const a = nums(8); let c = 0;
  const x = { toString() { c++; if (c === 3) a.length = 2; return "2"; }, valueOf() { return this; } };
  let r = ""; try { mul(a, x, 8); } catch (e) { r = (e as Error).constructor.name; }
  console.log("toString", r, c, show(a));
}
{
  const a = nums(8); let c = 0; const hints: string[] = [];
  const x = { [Symbol.toPrimitive](h: string) { c++; hints.push(h); if (c === 3) a.length = 2; return 2; } };
  let r = ""; try { add(a, x, 8); } catch (e) { r = (e as Error).constructor.name; }
  console.log("toPrimitive", r, c, hints.join(), show(a));
}
