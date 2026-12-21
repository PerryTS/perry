// A tolerated `-0` (VFZERO1 control): `x` receives `i * -1`, `-0` for i = 0,
// and no use of it observes the sign of a zero: compares, `|`, `&`, `x + 1`,
// `x - 3`, `5 - x` (each result is never `-0`, for `x = -0` too) and
// `x * 0.5 < 1`. The facts make `x` I32 by tolerance; the absorb witnesses
// at `x + 1`, `x - 3` and `5 - x` run with `x = 0` and must not stop.
function t(x: number): number {
  let s = 0;
  if (x * 0.5 < 1) s += 1;
  s += (x + 1) | 0;
  s += (x - 3) & 15;
  s += 5 - x;
  return s + (x | 0);
}
let out = "";
for (let i = 0; i < 3; i++) out += t(i * -1) + " ";
console.log(out);
