// An async function settles with the value it returns, and `await` resumes with
// the value it is given: an element read past the end of a number array or a
// typed array is `undefined`, not NaN.
const show = (tag: string, v: unknown): void => console.log(tag, typeof v, String(v));

function find(prices: number[], wanted: number): number {
  for (let i = 0; i < prices.length; i++) if (prices[i] === wanted) return i;
  return prices.length;
}

async function literal() { await 0; const a = [10, 20, 30]; return a[5]; }
async function fractions(i: number) { await 0; const a = [1.5, 2.5]; return a[i]; }
async function param(a: number[], i: number): Promise<number> { await 0; return a[i]; }
async function hole(i: number) { await 0; const a = new Array<number>(3); a[0] = 1; return a[i]; }
async function pushed(n: number, i: number) { await 0; const a: number[] = []; for (let k = 0; k < n; k++) a.push(k); return a[i]; }
async function either(a: number[], i: number) { await 0; return a[i] || a[i + 1]; }
async function both(a: number[], i: number) { await 0; return a[0] && a[i]; }
async function nullish(a: number[], i: number) { await 0; return a[i] ?? 7; }
async function compared(a: number[], i: number) { await 0; return a[i] === undefined; }
async function local(a: number[], i: number) { await 0; const v = a[i]; return v; }
async function kept(a: number[], i: number) { const v = a[i]; await 0; return v; }
async function captured(a: number[], i: number) { await 0; const read = () => a[i]; return read(); }
async function lastOfLoop(a: number[], n: number) { await 0; let v = a[0]; for (let i = 0; i < n; i++) v = a[i]; return v; }
async function inTry(a: number[], i: number) { try { await 0; return a[i]; } finally { a.push(1); } }
async function operand(a: number[], i: number) { const v = await a[i]; return v === undefined ? "none" : v; }
async function returnAwait(a: number[], i: number) { return await a[i]; }
async function lookup(prices: number[], wanted: number) { await 0; return prices[find(prices, wanted)]; }
const arrow = async (a: number[], i: number) => { await 0; return a[i]; };
async function bytes(i: number) { await 0; const b = new Uint8Array([7, 8]); return b[i]; }
async function doubles(i: number) { await 0; const b = new Float64Array([0.5, 1.5]); return b[i]; }
class Shelf { prices: number[] = [3, 4]; async at(i: number) { await 0; return this.prices[i]; } }

// A Number stays the Number that arithmetic makes of the read.
async function sum(a: number[], i: number) { await 0; return a[i] + 1; }
async function negated(a: number[], i: number) { await 0; return -a[i]; }
async function int32(a: number[], i: number) { await 0; return a[i] | 0; }

// A declared number that holds another value settles with that value.
class Box { n: number; constructor(n: number) { this.n = n; } async get() { await 0; return this.n; } }

// A binding that starts as a Number, and that code the function does not see
// rebinds to another value.
const junk = (n: number) => { const all: unknown[] = []; for (let i = 0; i < n; i++) all.push({ i, s: "s" + i }); return all.length; };
async function rebound(v: unknown) { let n = 1; const set = () => { n = v as number; }; await 0; set(); junk(200); return n; }
async function reboundLater(v: unknown) {
  let n = 1;
  const read = async () => { await 0; n = 2; await 0; junk(200); return n; };
  const set = async () => { await 0; n = v as number; };
  return (await Promise.all([read(), set()]))[0];
}
async function declared(n: number) { await 0; junk(200); return n; }
async function awaitedDeclared(n: number) { const v = await n; junk(200); return v; }
let total = 0;
async function moduleBinding() { await 0; total = total; await 0; junk(200); return total; }
const text = (v: unknown) => (typeof v === "object" ? JSON.stringify(v) : String(v));

async function main(): Promise<void> {
  const a = [1, 0, 3];
  show("literal", await literal());
  for (const i of [1, 2]) show("fractions", await fractions(i));
  for (const i of [2, 3, -1]) show("param", await param(a, i));
  for (const i of [0, 1, 9]) show("hole", await hole(i));
  for (const i of [3, 4]) show("pushed", await pushed(4, i));
  for (const i of [0, 1, 3]) show("either", await either(a, i));
  for (const i of [2, 3]) show("both", await both(a, i));
  for (const i of [2, 3]) show("nullish", await nullish(a, i));
  for (const i of [2, 3]) show("compared", await compared(a, i));
  for (const i of [2, 3]) show("local", await local(a, i));
  for (const i of [2, 3]) show("kept", await kept(a, i));
  for (const i of [2, 3]) show("captured", await captured(a, i));
  for (const n of [3, 4]) show("lastOfLoop", await lastOfLoop(a, n));
  for (const i of [0, 9]) show("inTry", await inTry([5], i));
  for (const i of [2, 3]) show("operand", await operand(a, i));
  for (const i of [2, 3]) show("returnAwait", await returnAwait(a, i));
  for (const wanted of [3, 8]) show("lookup", await lookup(a, wanted));
  for (const i of [2, 3]) show("arrow", await arrow(a, i));
  for (const i of [1, 2]) show("bytes", await bytes(i));
  for (const i of [1, 2]) show("doubles", await doubles(i));
  for (const i of [1, 2]) show("method", await new Shelf().at(i));
  for (const i of [2, 3]) show("sum", await sum(a, i));
  for (const i of [2, 3]) show("negated", await negated(a, i));
  for (const i of [2, 3]) show("int32", await int32(a, i));
  for (const text of ['["7"]', "[null]", "[true]"]) show("parsed", await param(JSON.parse(text), 0));
  const box = new Box(4);
  show("field", await box.get());
  for (const v of ["text", undefined, null]) { (box as any).n = v; show("field", await box.get()); }
  for (let i = 0; i < 40; i++) {
    for (const make of [() => ({ v: i }), () => "text " + i, () => undefined, () => i + 0.5]) {
      total = make() as number;
      const all = [await rebound(make()), await reboundLater(make()), await declared(make() as number), await awaitedDeclared(make() as number), await moduleBinding()];
      if (i % 13 === 0) console.log("bindings", all.map(text).join(" "));
      for (const v of all) if (text(v) !== text(make())) console.log("lost", i, text(v));
    }
  }
}
main();
