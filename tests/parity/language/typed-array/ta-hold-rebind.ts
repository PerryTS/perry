// R-TA-HOLD negative control. A GC never makes a held pair stale (every
// byte cell is an old-arena cell and never moves), so the control rebinds
// the binding instead: a held module-global Int32Array is replaced by user
// code that runs inside a runtime call of the live loop (every 997th
// iteration converts an object, `+p`, whose valueOf replaces `G`). The held
// length and base are recomputed after that call; without the refresh
// (PERRY_TA_HOLD_SABOTAGE=norefresh) the loop keeps reading the replaced
// array and the checksum differs.
let G: Int32Array = new Int32Array(64);
for (let q = 0; q < 64; q++) G[q] = q * 7 + 1;
let flips = 0;
const poke: any = {
  valueOf(): number {
    flips++;
    const old = G;
    G = new Int32Array(64);
    for (let q = 0; q < 64; q++) G[q] = (old[q] * 3 + flips) | 0;
    return flips;
  },
};
function run(n: number, p: any): number {
  let s = 0;
  let i = 0;
  while (i < n) {
    const j = i & 63;
    const v = i % 997 === 0 ? +p : i;
    s = (s * 3 + G[(j * 5) & 63] + G[(j * 3) & 63] + v) | 0;
    i++;
  }
  return s;
}
let out = 0;
for (let r = 0; r < 4; r++) {
  out = (out * 31 + run(100000, poke)) | 0;
  for (let q = 0; q < 64; q++) out = (out + G[q]) | 0;
}
console.log('ta-hold rebind ' + out + ' flips ' + flips);
