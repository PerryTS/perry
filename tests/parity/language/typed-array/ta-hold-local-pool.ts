// R-TA-HOLD-LOCAL over Node Buffers: a small `Buffer.allocUnsafe` / `Buffer.from`
// is a view into the shared pool (never held: R-TA-VIEW), `Buffer.alloc` and
// a large allocUnsafe own their bytes. Each local is written only outside its
// loop; the checksums must match node.
function fill(b: any, n: number): number {
  var s = 0;
  for (var i = 0; i < n; i++) {
    b[i % b.length] = (i * 7) & 255;
    s = (s * 3 + b[(i * 5) % b.length]) | 0;
  }
  return s;
}
function local(kind: number, n: number): string {
  var b: any = kind === 0 ? Buffer.allocUnsafe(16) : kind === 1 ? Buffer.from("abcdefghij")
    : kind === 2 ? Buffer.alloc(32) : Buffer.allocUnsafe(9000).fill(3);
  // allocUnsafe bytes are whatever the pool held: give them a value before the
  // checksum reads them (a call on the view, not a write of the local).
  if (kind === 0) b.fill(9);
  var s = 0;
  for (var i = 0; i < n; i++) {
    b[i % b.length] = (i * 13) & 255;
    s = (s * 5 + b[(i * 3) % b.length]) | 0;
  }
  return s + " " + b.length + " " + fill(b, 40);
}
const neighbour = Buffer.allocUnsafe(16);
neighbour.fill(1);
for (let k = 0; k < 4; k++) console.log("pool", k, local(k, 500));
let t = 0;
for (let q = 0; q < 16; q++) t += neighbour[q];
console.log("neighbour", t);
