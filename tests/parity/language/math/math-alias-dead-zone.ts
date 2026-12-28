// A const that holds a Math function is read by each call through it, before the
// arguments are evaluated: a call that runs before the declaration throws.
const attempt = (f: () => unknown): string => {
  try { return String(f()); } catch (e) { return (e as Error).name + ": " + (e as Error).message; }
};
let evaluated = 0;
const arg = (n: number): number => { evaluated++; return n; };

const uses: [string, () => number][] = [
  ["max", () => larger(1, 2)],
  ["min", () => smaller(1, 2)],
  ["pow", () => power(2, 5)],
  ["atan2", () => angle(0, 1)],
  ["imul", () => product(3, 4)],
  ["hypot", () => distance(3, 4)],
  ["floor", () => whole(2.5)],
  ["clamp", () => new Range(0, 10).clamp(12)],
];
const run = (when: string) => {
  for (const [name, use] of uses) console.log(when, name, attempt(use));
  console.log(when, "arguments", evaluated);
};
class Range {
  low: number;
  high: number;
  constructor(low: number, high: number) { this.low = low; this.high = high; }
  clamp(n: number) { return max(this.low, min(this.high, n)); }
}
run("before");

const max = Math.max;
const min = Math.min;
const pow = Math.pow;
const atan2 = Math.atan2;
const imul = Math.imul;
const hypot = Math.hypot;
const floor = Math.floor;

function larger(a: number, b: number) { return max(arg(a), arg(b)); }
function smaller(a: number, b: number) { return min(arg(a), arg(b)); }
function power(a: number, b: number) { return pow(arg(a), arg(b)); }
function angle(a: number, b: number) { return atan2(arg(a), arg(b)); }
function product(a: number, b: number) { return imul(arg(a), arg(b)); }
function distance(a: number, b: number) { return hypot(arg(a), arg(b)); }
function whole(n: number) { return floor(arg(n)); }
run("after");
