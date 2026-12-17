// INTSUM1 R-EXACT-SUM, compares: two exact chains past int32 compare as i64.
function cmp(x: number, y: number): string {
  let s = "";
  for (let i = 0; i < 4; i++) {
    if ((x << 20) + (y << 20) + i > 2147483647) s += "a";
    if ((x << 20) + (y << 20) === 2147483646 + i) s += "b";
    if ((x >>> 0) + i <= 4294967295) s += "c";
    if ((x << 20) - (y << 21) < -2147483648) s += "d";
  }
  return s;
}
console.log(cmp(2047, 2047), cmp(2048, 0), cmp(-1, 1), cmp(1, 2047));
