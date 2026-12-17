// Every Math function against Node bit for bit: V8 14.6's fdlibm
// (base::ieee754), Torque's Math.hypot (1, 2, 3 and N arguments, direct and
// through a property read) and the C library's pow (glibc's on Linux).
// Per function: a hash of the result bits over 4000 deterministic inputs
// (normal ranges, any finite double, multiples of pi/2 for the trig argument
// reduction, 1 +- 1e-6) and the first three results.
const buf = new ArrayBuffer(8);
const f64 = new Float64Array(buf);
const u32 = new Uint32Array(buf);
let s = 0x9e3779b9 | 0;
function next(): number {
  s ^= s << 13;
  s ^= s >>> 17;
  s ^= s << 5;
  return s >>> 0;
}
function rand01(): number {
  return next() / 4294967296;
}
function fromBits(hi: number, lo: number): number {
  u32[0] = lo >>> 0;
  u32[1] = hi >>> 0;
  return f64[0];
}
function input(k: number): number {
  switch (k % 7) {
    case 0: return 2 * rand01() - 1;
    case 1: return 20 * rand01() - 10;
    case 2: return 2000 * rand01() - 1000;
    case 3: return fromBits((next() & 0x800fffff) | (((next() % 2046) + 1) << 20), next());
    case 4: return Math.round(200 * rand01() - 100);
    case 5: return Math.round(1e6 * rand01()) * (Math.PI / 2) * (1 + (rand01() - 0.5) * 1e-15);
    default: return 1 + (rand01() - 0.5) * 1e-6;
  }
}
function hex(x: number): string {
  if (x !== x) return "NaN";
  f64[0] = x;
  return (u32[1] >>> 0).toString(16).padStart(8, "0") + (u32[0] >>> 0).toString(16).padStart(8, "0");
}
const N = 4000;
const xs: number[] = [];
const ys: number[] = [];
for (let i = 0; i < N; i++) {
  xs.push(input(i));
  ys.push(i % 3 === 0 ? Math.round(40 * rand01() - 20) : input(i + 3));
}
function report(name: string, f: (i: number) => number): void {
  let h = 0x811c9dc5 | 0;
  const first: string[] = [];
  for (let i = 0; i < N; i++) {
    const r = f(i);
    if (r !== r) {
      h = Math.imul(h ^ 0x7ff80000, 16777619);
    } else {
      f64[0] = r;
      h = Math.imul(h ^ u32[0], 16777619);
      h = Math.imul(h ^ u32[1], 16777619);
    }
    if (first.length < 3 && r !== Math.trunc(r)) first.push(hex(r));
  }
  console.log(name, (h >>> 0).toString(16), first.join(" "));
}
report("acos", (i) => Math.acos(xs[i]));
report("acosh", (i) => Math.acosh(xs[i]));
report("asin", (i) => Math.asin(xs[i]));
report("asinh", (i) => Math.asinh(xs[i]));
report("atan", (i) => Math.atan(xs[i]));
report("atanh", (i) => Math.atanh(xs[i]));
report("cbrt", (i) => Math.cbrt(xs[i]));
report("cos", (i) => Math.cos(xs[i]));
report("cosh", (i) => Math.cosh(xs[i]));
report("exp", (i) => Math.exp(xs[i]));
report("expm1", (i) => Math.expm1(xs[i]));
report("log", (i) => Math.log(xs[i]));
report("log10", (i) => Math.log10(xs[i]));
report("log1p", (i) => Math.log1p(xs[i]));
report("log2", (i) => Math.log2(xs[i]));
report("sin", (i) => Math.sin(xs[i]));
report("sinh", (i) => Math.sinh(xs[i]));
report("tan", (i) => Math.tan(xs[i]));
report("tanh", (i) => Math.tanh(xs[i]));
report("atan2", (i) => Math.atan2(xs[i], ys[i]));
report("pow", (i) => Math.pow(xs[i] % 50, ys[i] % 40));
report("**", (i) => (xs[(i + 1) % N] % 8) ** (ys[i] % 12));
report("hypot2", (i) => Math.hypot(xs[i], ys[i]));
report("hypot3", (i) => Math.hypot(xs[i], ys[i], xs[(i + 7) % N]));
report("hypot5", (i) => Math.hypot(xs[i], ys[i], xs[(i + 7) % N], ys[(i + 11) % N], 0.5));
const hyp: any = (Math as any)["hy" + "pot"];
report("hypot-dyn", (i) => hyp(xs[i], ys[i], xs[(i + 7) % N], ys[(i + 11) % N]));

const one = Number("1");
const inf = Number("Infinity");
console.log(Math.hypot(), Math.hypot(-3), Math.hypot(-0), Math.hypot(3, 4), Math.hypot(NaN, inf, 1));
console.log(Math.hypot(1e308, 1e308, 1e308), Math.hypot(1, 2, 3, 4, 5), Math.hypot(NaN, 1, 2, 3));
console.log(Math.hypot(1e-320, 3e-320, 4e-320), Math.hypot(0.1, 0.2, 0.3, 0.4, 0.5, 0.6));
console.log(one ** NaN, (-one) ** inf, one ** -inf, (-0) ** -3, Math.pow(NaN, 0), (-8) ** (1 / 3));
console.log(Math.acos(2 * one), Math.log(-one), Math.atanh(one), Math.atanh(-one), Math.log1p(-one));
console.log(Math.sin(1e300), Math.cos(1e22), Math.tan(Math.PI / 2), Math.sin(-0), Math.atan2(-0, -0));
console.log(Math.exp(709.78), Math.exp(-745.13), Math.expm1(1e-10), Math.cosh(710.4), Math.sinh(-710.4));
console.log(Math.cbrt(-27), Math.cbrt(5e-324), Math.log2(8), Math.log10(1000), Math.log2(3) * 1e16);
