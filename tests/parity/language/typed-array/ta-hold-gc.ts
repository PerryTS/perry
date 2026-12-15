// R-TA-HOLD GC reducer: a hot while loop holds a young proven Uint8Array
// parameter and a proven module-global Int32Array; every k-th iteration an
// allocating arm (array and string births) runs collections that move the
// young cell. The held length and base are recomputed after every call;
// without that refresh (PERRY_TA_HOLD_SABOTAGE=norefresh) the loop reads and
// writes the cell's old copy and the checksum differs.
let G: Int32Array = new Int32Array(64);
function churn(a: Uint8Array, n: number, k: number): number {
  const keep: any[][] = [];
  let s = 0; let i = 0; let c = 0;
  while (i < n) {
    const j = i % 48;
    a[j] = (a[j] + i) & 255;
    G[j & 63] = (G[(j * 5) & 63] + a[(j * 7) % 48]) | 0;
    s = (s + a[(j * 11) % 48] + G[(j * 3) & 63]) | 0;
    if (i % k === 0) { keep[c & 255] = [i, [i, i + 1], 'k' + i]; c++; }
    i++;
  }
  let t = 0;
  for (let q = 0; q < 48; q++) t = (t * 31 + a[q]) | 0;
  return (s ^ t) | 0;
}
let out = 0;
for (let r = 0; r < 12; r++) {
  const t = new Uint8Array(48);
  for (let q = 0; q < 48; q++) t[q] = q + r;
  out = (out * 31 + churn(t, 200000, 3 + r)) | 0;
  for (let q = 0; q < 64; q++) out = (out + G[q]) | 0;
}
console.log('ta-hold gc ' + out);
