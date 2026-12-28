// Sums and bit operators over array elements: the running value and the answer
// are the same whether the loop runs in its guarded copy or leaves it.
type Loop = (a: number[], n: number) => number;
// These loops see arrays of numbers only and stay inside them, so each has a
// guarded copy.
const loops: [string, Loop][] = [
  ["add", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }],
  ["add from -0", (a, n) => { let s = -0; for (let i = 0; i < n; i++) s += a[i]; return s; }],
  ["product", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s += a[i] * a[i]; return s; }],
  ["add | 0", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s = (s + a[i]) | 0; return s; }],
  ["add | 0, element first", (a, n) => { let s = 7; for (let i = 0; i < n; i++) s = (a[i] + s) | 0; return s; }],
  ["subtract | 0", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s = (s - a[i]) | 0; return s; }],
  ["subtract | 0, element first", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s = (a[i] - s) | 0; return s; }],
  ["xor", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s ^= a[i]; return s; }],
  ["and", (a, n) => { let s = -1; for (let i = 0; i < n; i++) s &= a[i]; return s; }],
  ["or", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s = a[i] | s; return s; }],
  ["shift", (a, n) => { let s = 1; for (let i = 0; i < n; i++) s = (s << a[i]) ^ i; return s; }],
];
const filled = (f: (i: number) => number): number[] => {
  const a: number[] = [];
  for (let i = 0; i < 300; i++) a.push(f(i));
  return a;
};
const at = (k: number, v: number): number[] => filled((i) => (i === k ? v : i));
const hole = filled((i) => i);
delete hole[150];
const arrays: [string, number[]][] = [
  ["whole", filled((i) => i * 3 - 400)],
  ["wraps", filled((i) => 2147483647 - i)],
  ["wraps below", filled((i) => -2147483648 + i)],
  ["just past int32", filled((i) => (i % 2 ? 2147483648 : -2147483649))],
  ["fractions", filled((i) => i / 4 - 20)],
  ["huge", filled((i) => i * 4294967311)],
  ["past 2^53", filled((i) => 9007199254740991 + i * 2)],
  ["beyond 2^63", at(200, 1e20)],
  ["NaN late", at(299, NaN)],
  ["Infinity", at(150, -Infinity)],
  ["minus zeros", filled(() => -0)],
  ["a hole", hole],
  ["empty", []],
];
const show = (v: unknown): string =>
  Object.is(v, -0) ? "-0" : typeof v === "string" ? "text " + v.length + " " + v.slice(0, 24) : String(v);
for (const [name, loop] of loops)
  for (const [kind, a] of arrays) console.log(`${name}, ${kind}: ${show(loop(a, a.length))}`);

// These loops also see elements that are no numbers, and run past the end.
const mixed: [string, Loop][] = [
  ["add", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }],
  ["add | 0", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s = (s + a[i]) | 0; return s; }],
  ["subtract | 0", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s = (s - a[i]) | 0; return s; }],
  ["xor", (a, n) => { let s = 0; for (let i = 0; i < n; i++) s ^= a[i]; return s; }],
];
const odd: [string, any][] = [
  ["a number", 5], ["a string", "5"], ["undefined", undefined], ["null", null],
  ["an object", { valueOf: () => 9 }], ["a bigint", 5n],
  ["a fraction", 100.75], ["past int32", 4294967301], ["past int32 below", -2147483653],
  ["beyond 2^63", 1e20], ["NaN", NaN], ["Infinity", Infinity], ["minus zero", -0], ["a hole", 0],
];
for (const [name, loop] of mixed)
  for (const [kind, v] of odd) {
    const a: any[] = [];
    for (let i = 0; i < 300; i++) a.push(i === 100 ? v : i);
    if (kind === "a hole") delete a[100];
    for (const n of [300, 301]) {
      try { console.log(`${name}, ${kind}, ${n}: ${show(loop(a, n))}`); }
      catch (e) { console.log(`${name}, ${kind}, ${n}: ${(e as Error).name}`); }
    }
  }
