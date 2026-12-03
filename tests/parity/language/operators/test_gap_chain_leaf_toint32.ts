// CHAIN-LEAF: a Number local without an i32 slot read by a bitwise operator
// joins the i32 chain of (h + (f >>> 16)) | 0 through ToInt32/ToUint32.
function mix(seed: number, scale: number, add: number): number {
  let f = seed;
  let h = 7;
  f = f * scale + add;
  h = (h + (f >>> 16)) | 0;
  h = (h + (f & 255)) | 0;
  h = (h + (f << 3)) | 0;
  h = (h ^ (f >> 2)) | 0;
  return h;
}
const seeds = [0, -0, NaN, Infinity, -Infinity, 2147483647, 2147483648, 4294967296 + 5, -2147483649,
  0.5, -0.5, 1.9, -1.9, 65535.99, 1e21, -1e21, 9007199254740993, 4294967301.7];
const out: string[] = [];
for (const s of seeds) {
  out.push(String(mix(s, 1, 0)) + ',' + String(mix(s, 1.5, 7.25)) + ',' + String(mix(s, 1, 0.5)));
}
console.log(out.join("\n"));
let g = 0.5;
let acc = 0;
for (let i = 0; i < 2000; i++) {
  g = g * 1.5 + 7.25;
  if (g > 1e12) g = g - 1e12;
  acc = (acc + (g >>> 16)) | 0;
}
console.log(acc);
