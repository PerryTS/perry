// The binding behind a leading guard is declared `number`; the parameter
// may still hold anything. Every later read sees the value that was passed.
function show(v: any): string { return typeof v + "/" + (typeof v === "object" && v !== null ? "obj" : String(v)); }
function attempt(f: () => string): string { try { return f(); } catch (e: any) { return e.constructor.name; } }
const log: string[] = [];
function diffed(n: number, pos: number, a: number[]): string {
  const left = n - pos;
  if (left < 4) return "short:" + show(left);
  return show(pos) + ":" + show(pos + 1) + ":" + show(a[pos]) + ":" + (pos === (7 as any)) + ":" + show(-pos) + ":" + show(pos * 2);
}
function direct(x: number, a: number[]): string {
  if (x > 100) return "big";
  return show(x) + ":" + show(x + 1) + ":" + show(a[x]) + ":" + show(x | 0) + ":" + show(x - 1) + ":" + (x < 8);
}
function minuend(n: number, pos: number): string {
  if (n - pos < 4) return "short";
  return show(n) + ":" + show(n + pos) + ":" + show(n - 1);
}
function thrower(x: number): string {
  if (x < 0) throw new RangeError("neg");
  let s = 0;
  for (let i = 0; i < 3; i++) s = s + x;
  return show(s) + ":" + show(x);
}
const vs: any[] = [7, "7", undefined, null, true, NaN, -0, 2.5, Infinity, -Infinity, "", "x", [7],
  { valueOf() { log.push("v"); return 7; } }, { toString() { log.push("s"); return "7"; } }, 7n, 200n, 9007199254740993n, Symbol.iterator];
const a = [10, 11, 12, 13, 14, 15, 16, 17, 18];
for (let i = 0; i < vs.length; i++) {
  const v = vs[i];
  console.log(i, attempt(() => diffed(20, v, a)));
  console.log(i, attempt(() => diffed(v, 1, a)), attempt(() => diffed(20n as any, v, a)));
  console.log(i, attempt(() => direct(v, a)));
  console.log(i, attempt(() => minuend(v, 1)), attempt(() => minuend(v, v)));
  console.log(i, attempt(() => thrower(v)));
}
console.log(log.length, log.join(""));
// The guarded parameter itself is returned: the caller gets the very value
// it passed (an object keeps its identity), also through an unknown callee.
function back(x: number): number {
  if (x > 100) return -1;
  return x;
}
function backDiff(x: number): number {
  if (20 - x < 4) return -1;
  return x;
}
function backNamed(n: number, x: number): number {
  const left = n - x;
  if (left < 4) return -1;
  let r = x;
  for (let i = 0; i < 2; i++) r = x;
  return r;
}
function raw(f: () => unknown, v: unknown): string {
  try {
    const r = f();
    return typeof r + "/" + (typeof r === "object" && r !== null ? "obj" : String(r)) + "/" + (r === v) + "/" + Object.is(r, v);
  } catch (e: any) {
    return e.constructor.name;
  }
}
const backs: ((x: number) => number)[] = [back, backDiff, (x) => backNamed(20, x)];
const more: any[] = [...vs, false, 0, 16, 17, 100, 101, "abc", "101", 4294967296, -9007199254740992, [], [1, 2], {}, () => 1, new Date(0)];
for (let i = 0; i < more.length; i++) {
  const v = more[i];
  console.log(i, raw(() => back(v), v), raw(() => backDiff(v), v), raw(() => backNamed(20, v), v));
  for (let k = 0; k < backs.length; k++) console.log(i, k, raw(() => backs[k](v), v));
}
