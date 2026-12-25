// R-I32-NEG-CLZ: unary minus and Math.clz32 inside int32 expressions.
// `-x` is an int32 only under a ToInt32 consumer; a materialized `-x` keeps
// -0 and 2^31. Math.clz32 of anything is an integer in [0, 32].
// R-COERCE-ARM: the residual ToNumber of an arithmetic operand still runs
// after both operands are evaluated.

function show(label: string, v: unknown): void {
  console.log(label, Object.is(v, -0) ? "-0" : String(v));
}

// The oxipng word-compare shape: lowest differing byte of two words.
function firstDiffByte(a: number, b: number): number {
  let len = 0;
  const diff = a ^ b;
  if (diff !== 0) {
    len += (31 - Math.clz32(diff & -diff)) >>> 3;
  }
  return len;
}

function lowestBit(d: number): number {
  return d & -d;
}

function negLoop(n: number): number {
  let acc = 0;
  for (let i = 0; i < n; i++) {
    acc = (acc + ((i * 7) & -i) + (-i | 0) + (-i >>> 28)) | 0;
  }
  return acc;
}

function clzLoop(n: number): number {
  let acc = 0;
  for (let i = -n; i < n; i++) {
    acc = (acc + Math.clz32(i) + Math.clz32(i & -i) + Math.clz32(-i)) | 0;
  }
  return acc;
}

function negValue(i: number): number {
  const n = -i;
  return n;
}

function negTimes(i: number, k: number): number {
  return -i * k;
}

function negSum(i: number): number {
  return -i + -i;
}

function lastNeg(n: number): number {
  let acc = 1;
  for (let i = n; i >= 0; i--) {
    acc = -i;
  }
  return acc;
}

function wideClz(a: number, b: number): number {
  let x = a | 0;
  let y = b | 0;
  return Math.clz32(x + y) + Math.clz32(x * 3 - y);
}

const words: Array<[number, number]> = [
  [0x01020304, 0x01020305],
  [0x01020304, 0x01021304],
  [0x01020304, 0x01120304],
  [0x01020304, 0x11020304],
  [0xffffffff, 0x7fffffff],
  [0, 0x80000000],
  [-1, 0],
];
for (const [a, b] of words) show("firstDiffByte", firstDiffByte(a, b));
for (const d of [1, 2, 12, 0x80000000, -0x80000000, -1, 0, 6.5, -6.5, 2 ** 32 + 8, NaN, Infinity]) {
  show("lowestBit " + d, lowestBit(d));
}
show("negLoop", negLoop(1000));
show("clzLoop", clzLoop(300));

// A materialized `-x` keeps -0 and 2^31.
show("negValue 0", negValue(0));
show("negValue 5", negValue(5));
show("negValue min", negValue(-2147483648));
show("negValue min|0", negValue(-2147483648) | 0);
show("negValue min>>>0", negValue(-2147483648) >>> 0);
show("negTimes 0 3", negTimes(0, 3));
show("negTimes 0 -3", negTimes(0, -3));
show("negSum 0", negSum(0));
show("lastNeg", lastNeg(4));
show("1/lastNeg", 1 / lastNeg(4));
const m = -2147483648 | 0;
show("-m", -m);
show("-m|0", -m | 0);
show("-m>>>0", -m >>> 0);
show("-m&-1", -m & -1);
show("x>>-k", 256 >> -m);

// Math.clz32 of every kind of operand.
const clzIn: unknown[] = [
  0, -0, 1, -1, 31, 0x80000000, -0x80000000, 2 ** 32, 2 ** 32 + 1, 2 ** 53, -0.5, 0.9, 1.5,
  NaN, Infinity, -Infinity, "8", "abc", "", " 16 ", null, undefined, true, false, [], [16], [1, 2],
  { valueOf: () => 1 }, { toString: () => "4" },
];
for (const v of clzIn) show("clz32 " + (typeof v === "object" && v !== null ? JSON.stringify(v) ?? "obj" : String(v)), Math.clz32(v as number));
try {
  Math.clz32(1n as unknown as number);
  console.log("clz32 bigint: no throw");
} catch (e) {
  console.log("clz32 bigint:", (e as Error).constructor.name);
}
show("wideClz", wideClz(2147483647, 2147483647));
show("wideClz neg", wideClz(-2147483648, 5));

// `-x` of non-Numbers under a ToInt32 operator.
const log: string[] = [];
const o = { valueOf() { log.push("o"); return 3; } };
show("-o & 7", -(o as unknown as number) & 7);
show("-'3' | 0", -("3" as unknown as number) | 0);
show("-true ^ 0", -(true as unknown as number) ^ 0);
show("-null >> 0", -(null as unknown as number) >> 0);
show("-undefined | 0", -(undefined as unknown as number) | 0);
show("-10n & 3n", String(-10n & 3n));
try {
  console.log(String((-10n as unknown as number) & 3));
} catch (e) {
  console.log("-10n & 3:", (e as Error).constructor.name);
}

// Residual ToNumber after both operands, in source order.
function pick(flag: boolean, a: unknown, b: number): number {
  return (flag ? a : b) as number;
}
function step(tag: string): number {
  log.push(tag);
  return 1;
}
log.length = 0;
show("ternary o ^", ((true ? o : 5) as unknown as number) ^ step("r"));
console.log(log.join(","));
log.length = 0;
show("ternary o -", ((true ? o : 5) as unknown as number) - step("r"));
console.log(log.join(","));
log.length = 0;
show("ternary str *", (pick(true, "7", 2)) * step("r"));
show("ternary num *", (pick(false, "7", 2)) * step("r"));
show("ternary bool -", (pick(true, true, 2)) - 0.5);
show("ternary undef -", (pick(true, undefined, 2)) - 1);
let s = 0;
for (let i = 0; i < 100; i++) {
  s = (s + ((((i & 1) === 0 ? i : (i % 3 === 0 ? String(i) : i)) as unknown as number) ^ (i * 3))) | 0;
}
show("ternary loop", s);
console.log(log.join(","));
