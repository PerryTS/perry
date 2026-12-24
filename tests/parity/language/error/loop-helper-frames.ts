// A helper that loops over a typed array keeps its frame in `err.stack`
// when it runs as a part of its caller.
// The functions of `want` are in the stack in this order, each once.
const has = (stack: any, want: string): string => {
  const lines = String(stack).split("\n").slice(1); let at = -1;
  for (const w of want.split(" ")) {
    const hits = lines.map((l, i) => (new RegExp("\\b" + w + "\\b").test(l.replace(/\(.*|file:.*/, "")) ? i : -1)).filter((i) => i >= 0);
    if (hits.length !== 1 || hits[0] <= at) return w + " is missing, doubled or out of order in\n" + lines.join("\n");
    at = hits[0];
  }
  return want;
};
// One helper per case: a helper with many call sites is not copied.
function sum1(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function sum2(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function sum3(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function sum4(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function sum5(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function sum6(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function sum7(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function sum9(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function sum10(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function sum11(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function sum12(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function fill1(a: Uint8Array, n: number, v: number): void { for (let i = 0; i < n; i++) a[i] = v; }
function fill2(a: Uint8Array, n: number, v: number): void { for (let i = 0; i < n; i++) a[i] = v; }
function last(a: Uint8Array, b: Uint8Array, n: number): number { let k = 0; for (let i = 0; i < n; i++) k = k + a[i]; return b[k & 1] + 1; }
// Each caller has a loop of its own, so it stays a function.
function once(a: Uint8Array, n: number): number { let r = 0; for (let j = 0; j < 2; j++) r = r + sum1(a, n); return r + 1; }
function twice(a: Uint8Array, b: Uint8Array, n: number): number { let r = 0; for (let j = 0; j < 2; j++) { r = r + sum2(a, n); r = r + 2 * sum2(b, n); } return r; }
function write(a: Uint8Array, n: number): number { for (let j = 0; j < 2; j++) fill1(a, n, 9); return 7; }
function result(a: Uint8Array, b: Uint8Array): number { let r = 0; for (let j = 0; j < 2; j++) r = r + last(a, b, 2); return r; }
function operand(a: Uint8Array, n: number): number { let r = 0; for (let j = 0; j < 2; j++) r = r + sum3(a, n); return r; }
function value(a: Uint8Array, n: number, v: number): number { for (let j = 0; j < 2; j++) fill2(a, n, v); return 7; }
function trapped(a: Uint8Array, n: number): number { let r = 0; for (let j = 0; j < 2; j++) r = r + sum4(a, n); return r; }
function caught(a: Uint8Array, n: number): string { for (let j = 0; j < 2; j++) try { return String(sum5(a, n)); } catch (e) { return "in " + has((e as Error).stack, "sum5 caught"); } return ""; }
function around(a: Uint8Array, x: any): number { let r = 0; for (let j = 0; j < 2; j++) { r = r + sum6(a, 2); r = r + x.y.z; } return r; }
class Pages { total(a: Uint8Array, n: number): number { let r = 0; for (let j = 0; j < 2; j++) r = r + sum7(a, n); return r; } }
async function later(a: Uint8Array, n: number): Promise<number> { let r = 0; for (let j = 0; j < 2; j++) r = r + sum9(a, n); return r + 1; }
function down(a: Uint8Array, n: number, x: any): number { let r = 0; for (let j = 0; j < 2; j++) r = r + sum10(a, 2); return n === 0 ? r + x.y.z : down(a, n - 1, x) + r; }
function counted(this: any, a: Uint8Array): string { let r = 0; for (let j = 0; j < 2; j++) r = r + sum11(a, 2); return r + "," + arguments.length + "," + String(this?.tag); }
const show = (n: string, want: string, f: () => any) => {
  try { console.log(n, f()); } catch (e) { console.log(n, (e as Error).name, has((e as Error).stack, want)); }
};
const u = new Uint8Array([1, 2, 3, 4]);
const none: any = null, missing: any = undefined;
const bad: any = { valueOf(): number { throw new RangeError("no"); } };
const seen: string[] = [];
const spy: any = { valueOf(): number { const o: any = {}; (Error as any).captureStackTrace(o); seen.push(has(o.stack, "valueOf sum1 once")); return 2; } };
const trap: any = new Proxy([1, 2, 3], { get(t: any, k: any) { if (k === "1") throw new EvalError("trap"); return t[k]; } });
show("plain", "", () => [once(u, 4), twice(u, u, 3), write(u, 2), result(u, u), operand(u, 2), value(u, 1, 3), trapped(u, 4), new Pages().total(u, 2)].join());
show("null", "sum1 once", () => once(none, 2));
show("undefined", "sum1 once", () => once(missing, 2));
show("null in a write", "fill1 write", () => write(none, 2));
show("null in the result", "last result", () => result(u, none));
show("first of two", "sum2 twice", () => twice(none, u, 2));
show("second of two", "sum2 twice", () => twice(u, none, 2));
show("throw in an operand", "valueOf sum3 operand", () => operand(u, bad));
show("throw in a value", "valueOf fill2 value", () => value(u, 2, bad));
show("throw in a trap", "get sum4 trapped", () => trapped(trap, 3));
show("caught", "", () => caught(none, 2));
show("behind it", "around", () => around(u, {}));
try { around(u, {}); } catch (e) { console.log("no helper left behind", /\bsum6\b/.test(String((e as Error).stack))); }
show("method", "sum7 total", () => new Pages().total(none, 2));
try { down(u, 2, {}); } catch (e) { console.log("recursion", String((e as Error).stack).split("\n").filter((l) => /\bdown\b/.test(l.replace(/\(.*/, ""))).length); }
show("callback without a name", "sum12", () => { let r = 0; for (let j = 1; j < 9; j++) r = r + sum12(none, j); return r; });
show("this and arguments", "", () => counted.call({ tag: "t" }, u));
show("captureStackTrace", "", () => { seen.length = 0; const r = once(u, spy); return r + " " + seen.length + " " + seen[0]; });
(Error as any).prepareStackTrace = (e: any, sites: any[]) => "prepared\n" + sites.map((s) => String(s.getFunctionName())).join("\n");
const prepared: [string, () => any][] = [["sum1 once", () => once(none, 2)], ["sum2 twice", () => twice(u, none, 2)], ["valueOf sum3 operand", () => operand(u, bad)]];
for (const [want, f] of prepared) try { f(); } catch (e) { console.log("prepareStackTrace", has((e as any).stack, want)); }
(Error as any).prepareStackTrace = undefined;
later(none, 2).catch((e) => console.log("async", e.name, has(e.stack, "sum9")));
export {};
