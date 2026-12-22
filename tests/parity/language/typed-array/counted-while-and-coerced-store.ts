// A counted `while` and `s = a + b; s = s >>> 0` are rewritten to the `for`
// loop and the single store the loop tiers match. Every case here must keep
// what the source spelling does: `continue` skipping the increment, a counter
// read after the loop or captured per iteration, BigInt operands that throw
// after the first store, values that are not Numbers, and early exits.
function show(label: string, f: () => unknown): void {
  try { console.log(label, String(f())); } catch (e) { console.log(label, "threw", (e as Error).name); }
}
function sumWhile(a: Uint32Array): number { let s = 0, i = 0; while (i < a.length) { s = (s + a[i]) >>> 0; i++; } return s; }
function sumTwo(a: Uint32Array): number { let s = 0; for (let i = 0; i < a.length; i++) { s += a[i]; s = s >>> 0; } return s; }
function sumBoth(a: any, n: number): any { let s: any = 0; let i = 0; while (i < n) { s = s + a[i]; s = s | 0; i = i + 1; } return s; }
function sumF64(a: Float64Array): number { let s = 0, i = 0; while (i < a.length) { s += a[i]; ++i; } return s; }
function afterLoop(a: Uint32Array): string { let s = 0; let i = 0; while (i < a.length) { s = (s + a[i]) >>> 0; if (s > 50) break; i++; } return i + ":" + s; }
function skips(a: Uint32Array): string {
  let s = 0, i = 0, guard = 0;
  while (i < a.length) { if (guard++ > 40) break; if (a[i] === 5 && guard < 20) continue; s += a[i]; i++; }
  return s + ":" + guard;
}
function labels(a: Uint32Array): number {
  let s = 0;
  outer: for (let k = 0; k < 4; k++) { let i = 0; while (i < a.length) { if (a[i] === 5) continue outer; s = s + a[i] * (k + 1); i++; } }
  return s;
}
function innerContinue(a: Uint32Array): number {
  let s = 0, i = 0;
  while (i < a.length) { for (let j = 0; j < 3; j++) { if (j === 1) continue; s = s + a[i] + j; } i++; }
  return s;
}
function captured(n: number): string {
  const fs: (() => number)[] = []; let i = 0;
  while (i < n) { fs.push(() => i); i++; }
  return fs.map((f) => f()).join(",");
}
function twice(a: Uint32Array): number {
  let t = 0;
  for (let r = 0; r < 3; r++) { let i = 0; while (i < a.length) { t = (t * 31 + a[i]) >>> 0; i++; } }
  return t;
}
function countdown(n: number): string { let i = 9, s = ""; while (i > n) { s = s + i; i--; } return s; }
function movingBound(): string { const q: number[] = [1, 2, 3]; let i = 0, s = 0; while (i < q.length) { s += q[i]; if (q[i] === 2) q.push(10); i++; } return s + ":" + q.length; }
function writesCounter(n: number): string { let i = 0, s = ""; while (i < n) { s += i; if (i === 3) i = 6; i++; } return s; }
function returnsEarly(a: Uint32Array): number { let i = 0, s = 0; while (i < a.length) { s = s + a[i]; if (s > 9) return i; i++; } return -1; }
function objectSum(x: any, y: any): any { let s = x; s = s + y; s = s >>> 0; return s; }
function inTry(x: any, y: any): string { let s = x; try { s = s + y; s = s >>> 0; } catch (e) { return "caught " + String(s); } return "ok " + s; }
function closureSees(x: any, y: any): string {
  let s = x; const read = () => String(s);
  const run = () => { s = s + y; s = s >>> 0; };
  try { run(); } catch (e) { return "caught " + read(); }
  return "ok " + read();
}
let moduleS: any = 3;
function moduleBinding(y: any): string { moduleS = moduleS + y; moduleS = moduleS >>> 0; return String(moduleS); }
function ops(a: number, b: number): string {
  let s = a; s = s + b; s = s & 255; let t = a; t = t * b; t = t ^ 7; let u = a; u = u - b; u = u >> 1; let v = a; v = v + b; v = v << 3; let w = a; w = w + b; w = w >>> 33;
  return [s, t, u, v, w].join(",");
}
async function asyncSum(a: Uint32Array): Promise<number> { let s = 0, i = 0; while (i < a.length) { s += a[i]; s = s >>> 0; await null; i++; } return s; }
function* gen(a: Uint32Array): Generator<number> { let s = 0, i = 0; while (i < a.length) { s += a[i]; s = s >>> 0; yield s; i++; } }

const a = new Uint32Array([1, 2, 4294967295, 5, 7, 11]);
const empty = new Uint32Array(0);
const big = new Uint32Array(100000); for (let i = 0; i < big.length; i++) big[i] = Math.imul(i, 2654435761) >>> 0;
const floats = new Float64Array([0.5, -0, NaN, 3]);
for (const [name, u] of [["a", a], ["empty", empty], ["big", big], ["view", new Uint32Array(big.buffer, 40, 777)]] as [string, Uint32Array][]) {
  show(name + " sumWhile", () => sumWhile(u)); show(name + " sumTwo", () => sumTwo(u)); show(name + " sumBoth", () => sumBoth(u, u.length));
  show(name + " afterLoop", () => afterLoop(u)); show(name + " twice", () => twice(u)); show(name + " early", () => returnsEarly(u));
  show(name + " labels", () => labels(u)); show(name + " inner", () => innerContinue(u));
}
show("skips", () => skips(a));
show("sumBoth oob", () => sumBoth(a, 9)); show("sumBoth strings", () => sumBoth(["1", "2", "x"], 3)); show("sumBoth bigint", () => sumBoth([1n], 1));
show("sumBoth objects", () => sumBoth([{ valueOf() { return 5; } }, null, true], 3));
show("sumF64", () => sumF64(floats)); show("sumF64 empty", () => Object.is(sumF64(new Float64Array(0)), 0)); show("sumF64 -0", () => Object.is(sumF64(new Float64Array([-0])), 0));
show("captured", () => captured(4)); show("countdown", () => countdown(3)); show("movingBound", movingBound); show("writesCounter", () => writesCounter(10));
show("objectSum", () => objectSum(4294967295, 2)); show("objectSum str", () => objectSum("1", 2)); show("objectSum big", () => objectSum(1n, 2n));
show("inTry", () => inTry(1n, 2n)); show("inTry ok", () => inTry(-1, 0)); show("closureSees", () => closureSees(1n, 2n)); show("closureSees ok", () => closureSees(-1, 0));
show("module", () => moduleBinding(-5)); show("module big", () => { moduleS = 1n; try { moduleBinding(2n); } catch (e) { return "caught " + String(moduleS); } return "no"; });
show("ops", () => ops(4294967295, 77)); show("ops frac", () => ops(-1.5, 2.25));
show("gen", () => [...gen(a)].join(","));
let topI = 0, topS = 0; while (topI < a.length) { topS += a[topI]; topS = topS >>> 0; topI++; } console.log("top", topI, topS);
asyncSum(a).then((v) => console.log("async", v));
