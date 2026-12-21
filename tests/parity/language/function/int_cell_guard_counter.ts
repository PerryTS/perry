// R-INT-CELL: readBit's shape. A closure over a bit counter and a byte
// buffer cell; the counter is guarded by `c > 0` before its decrement.
function decode(bytes: Uint8Array, n: number): number {
  var c = 0, d = 0, i = 0;
  function readBit(): number {
    if (c > 0) {
      c--;
      return (d >> c) & 1;
    }
    d = bytes[i++ % bytes.length];
    if (d == 0xff) {
      d = 0x7f;
    }
    c = 7;
    return (d >>> 7) & 1;
  }
  let sum = 0;
  for (let k = 0; k < n; k++) sum = (sum * 31 + readBit()) | 0;
  return sum;
}
const bytes = new Uint8Array(997);
for (let k = 0; k < bytes.length; k++) bytes[k] = (k * 73 + 11) & 255;
console.log(decode(bytes, 100000), decode(bytes, 7), decode(bytes, 0));
