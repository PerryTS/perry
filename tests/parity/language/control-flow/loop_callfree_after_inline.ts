// Loops that are call-free only after the helper calls are inlined; an
// allocating loop around them, so collections happen between entries.
function rd(a: Int32Array, i: number): number { return a[i]; }
function wr(a: Int32Array, i: number, v: number): void { a[i] = v; }
function mix(x: number, y: number): number { return (x * 31 + y) | 0; }
const a = new Int32Array(64);
const out: string[] = [];
let h = 0;
for (let round = 0; round < 200; round++) {
  for (let i = 0; i < 64; i++) wr(a, i, mix(rd(a, i), i + round));
  for (let i = 0; i < 72; i++) h = mix(h, rd(a, i) | 0);   // past the end: 0
  for (let i = 0; i < 8; i++) {
    const row = 8 * i;
    for (let k = 0; k < 8; k++) wr(a, row + k, mix(rd(a, row + k), rd(a, k + row + 1) | 0));
  }
  out.push("r" + round + ":" + (h & 0xff));
  if (out.length > 50) out.splice(0, 25);
}
console.log(h, out.length, out[0], out[out.length - 1], Array.from(a.slice(0, 6)).join(","));
