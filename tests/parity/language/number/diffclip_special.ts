// `len - x OP c` with a NaN, -0, a fraction, an infinity or a value past
// int32 in `x` or in `len`, on both sides of the test: a false comparison
// says nothing when an operand is NaN.
const tbl = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
function d_intx(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_intx(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_intl(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_intl(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_nanx(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_nanx(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_nanl(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_nanl(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_nzx(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_nzx(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_nzl(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_nzl(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_fracx(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_fracx(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_fracl(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_fracl(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_infx(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_infx(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_infl(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_infl(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_ninfx(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_ninfx(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_ninfl(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_ninfl(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_i32x(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_i32x(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_i32l(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_i32l(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_m32x(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_m32x(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_m32l(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_m32l(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_u32x(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_u32x(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_u32l(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_u32l(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_bigx(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_bigx(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function d_bigl(len: number, x: number): string {
  let o = "";
  if (len - x > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!(len - x <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= len - x) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = len - x;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ed_bigl(len: number, x: number): string {
  const r = len - x;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_intx(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_intx(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_intl(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_intl(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_nanx(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_nanx(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_nanl(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_nanl(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_nzx(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_nzx(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_nzl(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_nzl(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_fracx(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_fracx(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_fracl(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_fracl(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_infx(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_infx(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_infl(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_infl(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_ninfx(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_ninfx(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_ninfl(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_ninfl(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_i32x(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_i32x(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_i32l(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_i32l(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_m32x(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_m32x(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_m32l(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_m32l(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_u32x(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_u32x(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_u32l(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_u32l(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_bigx(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_bigx(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
function w_bigl(len: number, x: number): string {
  let o = "";
  if ((len - x) | 0 > 3) o += "A" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  else o += "B" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (!((len - x) | 0 <= 3)) o += " C" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  if (3 >= (len - x) | 0) o += " D" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  const r = (len - x) | 0;
  if (r > 3) return o + " E" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return o + " F" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
}
function ew_bigl(len: number, x: number): string {
  const r = (len - x) | 0;
  if (r <= 3) return "G" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x;
  return "H" + x + "|" + (x | 0) + "|" + (x <= 8) + "|" + (x >= 9) + "|" + tbl[x] + "|" + (x + 1) + "|" + 1 / x + "|" + (len - x) + "|" + (r | 0);
}
for (let i = 0; i < 14; i++) console.log("d_intx", i, d_intx(12, i), ed_intx(12, i));
for (let i = 0; i < 14; i++) console.log("d_intl", i, d_intl(12, i), ed_intl(12, i));
for (let i = 0; i < 14; i++) console.log("d_nanx", i, d_nanx(12, i), ed_nanx(12, i));
console.log("d_nanx special", d_nanx(12, NaN), ed_nanx(12, NaN));
console.log(d_nanx(NaN, NaN), ed_nanx(NaN, NaN));
for (let i = 0; i < 14; i++) console.log("d_nanl", i, d_nanl(12, i), ed_nanl(12, i));
console.log("d_nanl special", d_nanl(NaN, 5), ed_nanl(NaN, 5));
console.log(d_nanl(NaN, NaN), ed_nanl(NaN, NaN));
for (let i = 0; i < 14; i++) console.log("d_nzx", i, d_nzx(12, i), ed_nzx(12, i));
console.log("d_nzx special", d_nzx(12, -0), ed_nzx(12, -0));
console.log(d_nzx(-0, -0), ed_nzx(-0, -0));
for (let i = 0; i < 14; i++) console.log("d_nzl", i, d_nzl(12, i), ed_nzl(12, i));
console.log("d_nzl special", d_nzl(-0, 5), ed_nzl(-0, 5));
console.log(d_nzl(-0, -0), ed_nzl(-0, -0));
for (let i = 0; i < 14; i++) console.log("d_fracx", i, d_fracx(12, i), ed_fracx(12, i));
console.log("d_fracx special", d_fracx(12, 2.5), ed_fracx(12, 2.5));
console.log(d_fracx(2.5, 2.5), ed_fracx(2.5, 2.5));
for (let i = 0; i < 14; i++) console.log("d_fracl", i, d_fracl(12, i), ed_fracl(12, i));
console.log("d_fracl special", d_fracl(2.5, 5), ed_fracl(2.5, 5));
console.log(d_fracl(2.5, 2.5), ed_fracl(2.5, 2.5));
for (let i = 0; i < 14; i++) console.log("d_infx", i, d_infx(12, i), ed_infx(12, i));
console.log("d_infx special", d_infx(12, Infinity), ed_infx(12, Infinity));
console.log(d_infx(Infinity, Infinity), ed_infx(Infinity, Infinity));
for (let i = 0; i < 14; i++) console.log("d_infl", i, d_infl(12, i), ed_infl(12, i));
console.log("d_infl special", d_infl(Infinity, 5), ed_infl(Infinity, 5));
console.log(d_infl(Infinity, Infinity), ed_infl(Infinity, Infinity));
for (let i = 0; i < 14; i++) console.log("d_ninfx", i, d_ninfx(12, i), ed_ninfx(12, i));
console.log("d_ninfx special", d_ninfx(12, -Infinity), ed_ninfx(12, -Infinity));
console.log(d_ninfx(-Infinity, -Infinity), ed_ninfx(-Infinity, -Infinity));
for (let i = 0; i < 14; i++) console.log("d_ninfl", i, d_ninfl(12, i), ed_ninfl(12, i));
console.log("d_ninfl special", d_ninfl(-Infinity, 5), ed_ninfl(-Infinity, 5));
console.log(d_ninfl(-Infinity, -Infinity), ed_ninfl(-Infinity, -Infinity));
for (let i = 0; i < 14; i++) console.log("d_i32x", i, d_i32x(12, i), ed_i32x(12, i));
console.log("d_i32x special", d_i32x(12, 2147483648), ed_i32x(12, 2147483648));
console.log(d_i32x(2147483648, 2147483648), ed_i32x(2147483648, 2147483648));
for (let i = 0; i < 14; i++) console.log("d_i32l", i, d_i32l(12, i), ed_i32l(12, i));
console.log("d_i32l special", d_i32l(2147483648, 5), ed_i32l(2147483648, 5));
console.log(d_i32l(2147483648, 2147483648), ed_i32l(2147483648, 2147483648));
for (let i = 0; i < 14; i++) console.log("d_m32x", i, d_m32x(12, i), ed_m32x(12, i));
console.log("d_m32x special", d_m32x(12, -2147483648), ed_m32x(12, -2147483648));
console.log(d_m32x(-2147483648, -2147483648), ed_m32x(-2147483648, -2147483648));
for (let i = 0; i < 14; i++) console.log("d_m32l", i, d_m32l(12, i), ed_m32l(12, i));
console.log("d_m32l special", d_m32l(-2147483648, 5), ed_m32l(-2147483648, 5));
console.log(d_m32l(-2147483648, -2147483648), ed_m32l(-2147483648, -2147483648));
for (let i = 0; i < 14; i++) console.log("d_u32x", i, d_u32x(12, i), ed_u32x(12, i));
console.log("d_u32x special", d_u32x(12, 4294967296), ed_u32x(12, 4294967296));
console.log(d_u32x(4294967296, 4294967296), ed_u32x(4294967296, 4294967296));
for (let i = 0; i < 14; i++) console.log("d_u32l", i, d_u32l(12, i), ed_u32l(12, i));
console.log("d_u32l special", d_u32l(4294967296, 5), ed_u32l(4294967296, 5));
console.log(d_u32l(4294967296, 4294967296), ed_u32l(4294967296, 4294967296));
for (let i = 0; i < 14; i++) console.log("d_bigx", i, d_bigx(12, i), ed_bigx(12, i));
console.log("d_bigx special", d_bigx(12, 9007199254740992), ed_bigx(12, 9007199254740992));
console.log(d_bigx(9007199254740992, 9007199254740992), ed_bigx(9007199254740992, 9007199254740992));
for (let i = 0; i < 14; i++) console.log("d_bigl", i, d_bigl(12, i), ed_bigl(12, i));
console.log("d_bigl special", d_bigl(9007199254740992, 5), ed_bigl(9007199254740992, 5));
console.log(d_bigl(9007199254740992, 9007199254740992), ed_bigl(9007199254740992, 9007199254740992));
for (let i = 0; i < 14; i++) console.log("w_intx", i, w_intx(12, i), ew_intx(12, i));
for (let i = 0; i < 14; i++) console.log("w_intl", i, w_intl(12, i), ew_intl(12, i));
for (let i = 0; i < 14; i++) console.log("w_nanx", i, w_nanx(12, i), ew_nanx(12, i));
console.log("w_nanx special", w_nanx(12, NaN), ew_nanx(12, NaN));
console.log(w_nanx(NaN, NaN), ew_nanx(NaN, NaN));
for (let i = 0; i < 14; i++) console.log("w_nanl", i, w_nanl(12, i), ew_nanl(12, i));
console.log("w_nanl special", w_nanl(NaN, 5), ew_nanl(NaN, 5));
console.log(w_nanl(NaN, NaN), ew_nanl(NaN, NaN));
for (let i = 0; i < 14; i++) console.log("w_nzx", i, w_nzx(12, i), ew_nzx(12, i));
console.log("w_nzx special", w_nzx(12, -0), ew_nzx(12, -0));
console.log(w_nzx(-0, -0), ew_nzx(-0, -0));
for (let i = 0; i < 14; i++) console.log("w_nzl", i, w_nzl(12, i), ew_nzl(12, i));
console.log("w_nzl special", w_nzl(-0, 5), ew_nzl(-0, 5));
console.log(w_nzl(-0, -0), ew_nzl(-0, -0));
for (let i = 0; i < 14; i++) console.log("w_fracx", i, w_fracx(12, i), ew_fracx(12, i));
console.log("w_fracx special", w_fracx(12, 2.5), ew_fracx(12, 2.5));
console.log(w_fracx(2.5, 2.5), ew_fracx(2.5, 2.5));
for (let i = 0; i < 14; i++) console.log("w_fracl", i, w_fracl(12, i), ew_fracl(12, i));
console.log("w_fracl special", w_fracl(2.5, 5), ew_fracl(2.5, 5));
console.log(w_fracl(2.5, 2.5), ew_fracl(2.5, 2.5));
for (let i = 0; i < 14; i++) console.log("w_infx", i, w_infx(12, i), ew_infx(12, i));
console.log("w_infx special", w_infx(12, Infinity), ew_infx(12, Infinity));
console.log(w_infx(Infinity, Infinity), ew_infx(Infinity, Infinity));
for (let i = 0; i < 14; i++) console.log("w_infl", i, w_infl(12, i), ew_infl(12, i));
console.log("w_infl special", w_infl(Infinity, 5), ew_infl(Infinity, 5));
console.log(w_infl(Infinity, Infinity), ew_infl(Infinity, Infinity));
for (let i = 0; i < 14; i++) console.log("w_ninfx", i, w_ninfx(12, i), ew_ninfx(12, i));
console.log("w_ninfx special", w_ninfx(12, -Infinity), ew_ninfx(12, -Infinity));
console.log(w_ninfx(-Infinity, -Infinity), ew_ninfx(-Infinity, -Infinity));
for (let i = 0; i < 14; i++) console.log("w_ninfl", i, w_ninfl(12, i), ew_ninfl(12, i));
console.log("w_ninfl special", w_ninfl(-Infinity, 5), ew_ninfl(-Infinity, 5));
console.log(w_ninfl(-Infinity, -Infinity), ew_ninfl(-Infinity, -Infinity));
for (let i = 0; i < 14; i++) console.log("w_i32x", i, w_i32x(12, i), ew_i32x(12, i));
console.log("w_i32x special", w_i32x(12, 2147483648), ew_i32x(12, 2147483648));
console.log(w_i32x(2147483648, 2147483648), ew_i32x(2147483648, 2147483648));
for (let i = 0; i < 14; i++) console.log("w_i32l", i, w_i32l(12, i), ew_i32l(12, i));
console.log("w_i32l special", w_i32l(2147483648, 5), ew_i32l(2147483648, 5));
console.log(w_i32l(2147483648, 2147483648), ew_i32l(2147483648, 2147483648));
for (let i = 0; i < 14; i++) console.log("w_m32x", i, w_m32x(12, i), ew_m32x(12, i));
console.log("w_m32x special", w_m32x(12, -2147483648), ew_m32x(12, -2147483648));
console.log(w_m32x(-2147483648, -2147483648), ew_m32x(-2147483648, -2147483648));
for (let i = 0; i < 14; i++) console.log("w_m32l", i, w_m32l(12, i), ew_m32l(12, i));
console.log("w_m32l special", w_m32l(-2147483648, 5), ew_m32l(-2147483648, 5));
console.log(w_m32l(-2147483648, -2147483648), ew_m32l(-2147483648, -2147483648));
for (let i = 0; i < 14; i++) console.log("w_u32x", i, w_u32x(12, i), ew_u32x(12, i));
console.log("w_u32x special", w_u32x(12, 4294967296), ew_u32x(12, 4294967296));
console.log(w_u32x(4294967296, 4294967296), ew_u32x(4294967296, 4294967296));
for (let i = 0; i < 14; i++) console.log("w_u32l", i, w_u32l(12, i), ew_u32l(12, i));
console.log("w_u32l special", w_u32l(4294967296, 5), ew_u32l(4294967296, 5));
console.log(w_u32l(4294967296, 4294967296), ew_u32l(4294967296, 4294967296));
for (let i = 0; i < 14; i++) console.log("w_bigx", i, w_bigx(12, i), ew_bigx(12, i));
console.log("w_bigx special", w_bigx(12, 9007199254740992), ew_bigx(12, 9007199254740992));
console.log(w_bigx(9007199254740992, 9007199254740992), ew_bigx(9007199254740992, 9007199254740992));
for (let i = 0; i < 14; i++) console.log("w_bigl", i, w_bigl(12, i), ew_bigl(12, i));
console.log("w_bigl special", w_bigl(9007199254740992, 5), ew_bigl(9007199254740992, 5));
console.log(w_bigl(9007199254740992, 9007199254740992), ew_bigl(9007199254740992, 9007199254740992));
