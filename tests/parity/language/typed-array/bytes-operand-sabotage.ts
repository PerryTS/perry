// R-BYTES-OPERAND negative control: `path.format(o)` reads `o.dir`, whose
// getter transfers the buffer of `v` in the middle of the loop over `v`.
// The touch is `Any`, so `v` stays view-open. With
// PERRY_FACTS_SABOTAGE=bytesoperand every primitive builtin operand is a
// BytesOperand: the getter is not modelled, `v` is held, the transfer makes
// the held length stale and the verify build exits 86.
import * as path from "path";

const u = new Uint8Array(64);
for (let i = 0; i < u.length; i++) u[i] = i * 5 + 1;
const v = u.subarray(8, 40);
const o = {
  u,
  get dir(): string {
    (this.u.buffer as any).transfer();
    return "d";
  },
  base: "b",
};
function loop(r: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < r.length; i++) {
    if (i === 10) path.format(o);
    s = (s * 31 + (r[i] | 0)) >>> 0;
  }
  return s;
}
console.log("S", loop(v), v.length, u.length);
