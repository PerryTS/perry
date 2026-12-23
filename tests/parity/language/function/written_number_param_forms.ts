// Each write form on a parameter the facts prove Number: compound
// assignment, logical assignment, `**=`, a for-of and a for-in target, array
// and object destructuring assignment, and a catch binding that shadows the
// parameter. The first rows keep small, past-2^31 and fractional values in a
// parameter that is only read as a Number; the last rows read it as an integer,
// so the facts give it an int32 or an int64 slot. Every store must reach the
// slot the reads use.

const big = 2 ** 40;

// p += x
function addI(p: number, x: number): number { p += x; return p * 3; }
function addL(p: number, x: number): number { p += x; return p - 1; }
function addD(p: number, x: number): number { p += x; return p / 2; }
function addW(p: number, x: number): number { p += x; return p | 0; }
console.log("add", addI(3, 4), addI(-7, 2), addW(2147483000, 1000), addW(-2147483000, -1000), addL(big, 5), addL(big * 3, -big), addD(0.5, 0.25), addD(-0.5, 0.5));

// p ||= 1
function orI(p: number): number { p ||= 1; return p + 1; }
function orL(p: number): number { p ||= big; return p + 1; }
function orD(p: number): number { p ||= 0.5; return p * 2; }
console.log("or", orI(0), orI(5), orI(-3), orL(0), orL(big + 2), orD(0), orD(-0), orD(NaN), orD(2.5));

// p **= 2
function powI(p: number): number { p **= 2; return p + 1; }
function powL(p: number): number { p **= 2; return p - 1; }
function powD(p: number): number { p **= 2; return p; }
function powW(p: number): number { p **= 2; return p % 1000; }
console.log("pow", powI(3), powI(-4), powW(46341), powW(-46341), powL(big / 1024), powL(3000000), powD(1.5), powD(-0.5), powD(NaN));

// for (p of nums)
function ofI(p: number, nums: number[]): number { let s = p; for (p of nums) s += p; return s * 10 + p; }
function ofL(p: number, nums: number[]): number { let s = 0; for (p of nums) s += p % 7; return s + p; }
function ofD(p: number, nums: number[]): number { let s = p; for (p of nums) s += p; return s + p; }
console.log("of", ofI(1, [2, 3, 4]), ofI(9, []), ofL(big, [big + 1, big * 2 + 3]), ofL(5, []), ofD(0.5, [0.25, 1.125]), ofD(-0.5, []));

// for (p in o): the key is a string, so the parameter is not a Number binding.
function inI(p: any, o: object): any { let s = ""; for (p in o) s += p; return s + "|" + p + "|" + typeof p; }
function inL(p: any, o: object): any { for (p in o) {} return p; }
function inD(p: any, o: object): any { let n = 0; for (p in o) n += p.length; return n + ":" + p; }
console.log("in", inI(1, { a: 1, bc: 2 }), inI(2, {}), inL(big, { k: 1 }), inL(big + 1, {}), inD(0.5, { xy: 0 }), inD(1.5, {}));

// [p] = pair
function arrI(p: number, pair: number[]): number { const before = p; [p] = pair; return before * 100 + p; }
function arrL(p: number, pair: number[]): number { [p] = pair; return p + 1; }
function arrD(p: number, pair: number[]): number { let q = 0; [p, q] = pair; return p * q; }
console.log("arr", arrI(4, [7, 8]), arrI(-1, [2]), arrL(big, [big * 2]), arrL(big, [big + 7, 1]), arrD(0.5, [0.25, 4]), arrD(1.5, [-0.5, 0]));

// ({ p } = o)
function objI(p: number, o: { p: number }): number { const before = p; ({ p } = o); return before - p; }
function objL(p: number, o: { p: number }): number { ({ p } = o); return p + 2; }
function objD(p: number, o: { p: number; q: number }): number { let q = 0; ({ p, q } = o); return p / q; }
console.log("obj", objI(10, { p: 3 }), objI(-2, { p: -9 }), objL(big, { p: big * 5 }), objL(big - 1, { p: big }), objD(0.5, { p: 0.75, q: 0.5 }), objD(1.5, { p: -0, q: 1 }));

// catch (p) shadows a written Number parameter: the catch binding is its own
// binding, and the parameter keeps its value across the handler.
function catchI(p: number, x: number): string {
  p += x;
  let seen: any = 0;
  try { if (x > 0) throw "s" + x; p -= 1; } catch (p) { seen = p; p = "c"; seen += p; }
  p++;
  return p + ":" + seen;
}
function catchL(p: number, x: number): string {
  p += x;
  let seen: any = 0;
  try { if (x > 0) throw { v: x }; } catch (p: any) { seen = p.v; p = null; }
  p *= 2;
  return p + ":" + seen;
}
function catchD(p: number, x: number): string {
  p += x;
  let seen: any = 0;
  try { if (x > 0) throw x / 4; } catch (p: any) { p += 0.5; seen = p; }
  p /= 4;
  return p + ":" + seen;
}
console.log("catch", catchI(3, 4), catchI(5, -1), catchL(big, 3), catchL(big, -3), catchD(0.5, 0.25), catchD(1.5, -0.5));

// The same forms where the reads are element indexes and bit operations and
// the values stay small: the parameter then has an integer slot where the
// facts give it one, and each store must reach that slot.
const tab = new Int32Array(64);
for (let i = 0; i < 64; i++) tab[i] = i * i - 40;
function addK(p: number, x: number): number { p += x; return tab[p & 63] + (p | 0) + (p << 1); }
function orK(p: number): number { p ||= 3; return tab[p & 63] + (p >> 1) + (p ^ 5); }
function powK(p: number): number { p **= 2; return tab[p & 63] + (p | 0) + (p >> 1); }
function ofK(p: number, nums: number[]): number { let s = p | 0; for (p of nums) s = (s + tab[p & 63]) | 0; return s + (p | 0); }
function arrK(p: number, pair: number[]): number { const b = p | 0; [p] = pair; return tab[p & 63] + b + (p | 0); }
function objK(p: number, o: { p: number }): number { const b = p | 0; ({ p } = o); return tab[p & 63] + b + (p << 2); }
function catchK(p: number, x: number): string {
  p += x;
  let seen: any = 0;
  try { if (x > 0) throw "k" + x; } catch (p) { seen = p; p = "c"; seen += p; }
  return (tab[p & 63] + (p | 0)) + ":" + seen;
}
function stepK(p: number, end: number): number { let s = 0; for (; p < end; p++) s = (s + tab[p & 63]) | 0; return s ^ p; }
console.log("index", addK(3, 4), addK(-7, 2), orK(0), orK(9), powK(3), powK(-5), ofK(1, [2, 3, 4]), ofK(9, []), arrK(4, [7, 8]), arrK(-1, [2]), objK(10, { p: 3 }), objK(-2, { p: -9 }), catchK(3, 4), catchK(5, -1), stepK(2, 40), stepK(7, 7));

// Past 2^31 with bit operations on every read: an int64 slot.
function addQ(p: number, x: number): number { p += x; return (p | 0) ^ (p >>> 3) ^ (p << 1) ^ (p & 255); }
function orQ(p: number): number { p ||= 4294967301; return (p | 0) ^ (p >>> 3) ^ (p << 1) ^ (p & 255); }
function objQ(p: number, o: { p: number }): number { const b = p | 0; ({ p } = o); return b ^ (p >>> 3) ^ (p << 1) ^ (p & 255); }
function catchQ(p: number, x: number): string {
  p += x;
  let seen: any = 0;
  try { if (x > 0) throw x; } catch (p) { seen = p; p = null; }
  return ((p | 0) ^ (p >>> 3) ^ (p << 1) ^ (p & 255)) + ":" + seen;
}
console.log("wide", addQ(6442450944, 5), addQ(-6442450944, -9), orQ(0), orQ(8589934595), objQ(6442450947, { p: 8589934599 }), objQ(-6442450947, { p: -8589934599 }), catchQ(6442450944, 7), catchQ(-6442450944, -7));
