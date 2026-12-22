// R-DIFF-CLIP gate: at y = 2^53 the rounded difference no longer compares
// as the exact one; with a minuend past 2^53 its bound is not exact.
function g1(x: number): string {
  // 2097153 - x rounds to 2^53 for x = 2^21 - 2^53.
  if (2097153 - x <= 9007199254740992) return "in:" + (x >= -9007199252643839) + ":" + (x + 9007199252643840);
  return "out";
}
function g2(x: number): string {
  if (2097153 - x <= 9007199254740991) return "in:" + (x >= -9007199252643838) + ":" + (x + 9007199252643838);
  return "out";
}
function g3(d: number, x: number): string {
  if (d - x < 9007199254740991) return "lt:" + (x > 1) + ":" + (x >= 2) + ":" + x;
  if (d - x < 9007199254740992) return "lt2:" + (x > 0) + ":" + x;
  return "ge:" + (x <= 0) + ":" + (x < 1) + ":" + x;
}
function g4(d: number, x: number): string {
  // d may be past 2^53.
  const r = d - x;
  if (r >= 16) return "far:" + (x <= d - 16) + ":" + x;
  return "near:" + (x > d - 16) + ":" + x;
}
const xs = [-9007199252643840, -9007199252643839, -9007199252643838, 0, 5, -4096];
for (let i = 0; i < xs.length; i++) console.log(g1(xs[i]), g2(xs[i]));
const small = [1, 0, 2, -1, 3];
for (let i = 0; i < small.length; i++) console.log(g3(9007199254740992, small[i]), g3(9007199254740991, small[i]));
const ds = [9007199254740992, 9007199254740994, 9007199254740996, 100];
for (let i = 0; i < ds.length; i++)
  for (let j = 0; j < ds.length; j++) console.log(g4(ds[i], ds[j]), g4(ds[i], ds[j] - 17), g4(ds[i], small[j]));
// The one integer the ungated bound loses lies just outside int32: for
// x = -2^31 - 1 the difference 2^53 + 1 rounds to 2^53, so the test holds,
// and `x >= -2^31` does not.
function edge(x: number, t: number): number {
  if (9007197107257344 - x > 9007199254740992) return 0;
  return x - (t & 1);
}
function edgeNamed(x: number, t: number): number {
  const v = 9007197107257344 - x;
  if (v > 9007199254740992) return 0;
  let s = 0;
  for (let i = 0; i < 4; i++) s += (x ^ i) + (x === i ? 1 : 0);
  return s + x - (t & 1);
}
// x = -2^53 itself, against y = 2^53
function far(p: number): string {
  const x = 0 - (p >>> 0) * 4194304;
  const v = 1 - x;
  if (v > 9007199254740992) return "out";
  const q = x;
  return "in:" + (q === -9007199254740992) + ":" + (q + 1) + ":" + (q >= -9007199254740991);
}
const ps = [2147483646, 2147483647, 2147483648, 2147483649, 2147483650, 4294967295, 0, 1];
for (let i = 0; i < ps.length; i++) {
  const x = 2147483647 - (ps[i] >>> 0) * 2;
  console.log(x, edge(x, i), edgeNamed(x, i), far(ps[i]));
}
