// An async function settles with the Number it returns: a sum of int32
// values past int32, a -0 product and a uint32 are not their low 32 bits.
const MAX = 2147483647;
const MIN = -2147483648;
const show = (tag: string, v: unknown): void => console.log(tag, typeof v, Object.is(v, -0) ? "-0" : String(v));

async function add(a: number, b: number): Promise<number> { await null; return (a | 0) + (b | 0); }
async function sub(a: number, b: number): Promise<number> { await null; const x = a | 0, y = b | 0; return x - y; }
async function mul(a: number, b: number): Promise<number> { await null; return (a & 0xffff) * (b & 0xffff); }
async function negZero(a: number): Promise<number> { await null; const x = a & 15; return x * -1; }
async function negate(a: number): Promise<number> { await null; const x = a & 15; return -x; }
async function uint(a: number): Promise<number> { await null; return a >>> 0; }
async function uintStep(a: number): Promise<number> { await null; return (a >>> 0) + 1; }
async function pick(a: number, c: boolean): Promise<number> { await null; const x = a | 0; return c ? x + 1 : x; }
async function min(a: number, b: number): Promise<number> { await null; return Math.min((a | 0) + (b | 0), 7); }
async function max(a: number, b: number): Promise<number> { await null; return Math.max((a | 0) + (b | 0), 0); }
async function abs(a: number): Promise<number> { await null; return Math.abs(a | 0); }
async function awaited(a: Promise<number>): Promise<number> { const v = await a; return (v | 0) + (v | 0); }
async function small(a: number): Promise<number> { await null; return (a & 255) + 1; }
async function imul(a: number, b: number): Promise<number> { await null; return Math.imul(a, b); }
async function not(a: number): Promise<number> { await null; return ~a; }
async function loop(a: number): Promise<number> { await null; let s = 0; for (let i = 0; i < 3; i++) s += a | 0; return s; }
const arrow = async (a: number, b: number): Promise<number> => { await null; return (a | 0) + (b | 0); };
class Box { async sum(a: number, b: number): Promise<number> { await null; return (a | 0) + (b | 0); } }

// A product of a masked value and a shifted one is -0 for 0 * -1.
async function mixed(x: number, y: number): Promise<number> { await null; return (x & 15) * (y >> 28); }
async function mixedLocals(x: number, y: number): Promise<number> { await null; const a = x & 15, b = y >> 28; return a * b; }
async function mixedMax(x: number, y: number): Promise<number> { await null; return Math.max((x & 15) * (y >> 28), -5); }

// A module binding past int32, read after the await.
let g = 1;
async function late(): Promise<number> { await null; const v = g; return (v | 0) + v; }

async function main(): Promise<void> {
  const l = late();
  g = 1099511627776 + 11;
  show("late", await l);
  show("add", await add(MAX, 5));
  show("mixed", await mixed(0, -1));
  show("mixedLocals", await mixedLocals(0, -1));
  show("mixedMax", await mixedMax(0, -1));
  show("add low", await add(MIN, MIN));
  show("sub", await sub(MIN, 5));
  show("mul", await mul(65535, 65535));
  show("negZero", await negZero(0));
  show("negZero 3", await negZero(3));
  show("negate", await negate(0));
  show("uint", await uint(-1));
  show("uintStep", await uintStep(-1));
  show("pick", await pick(MAX, true));
  show("pick", await pick(MAX, false));
  show("min", await min(MAX, MAX));
  show("max", await max(MAX, MAX));
  show("abs", await abs(MIN));
  show("awaited", await awaited(Promise.resolve(MAX)));
  show("small", await small(511));
  show("imul", await imul(MAX, MAX));
  show("not", await not(MIN));
  show("loop", await loop(MAX));
  show("arrow", await arrow(MAX, 1));
  show("method", await new Box().sum(MAX, 1));
}
main();
