// R-TA-SLICE-OWNER (ta_slice.rs): a receiver's own `constructor` whose
// @@species returns a view over a buffer the program holds; the buffer is
// transferred in the middle of the loop over the slice result. Never
// proven (recv:own-constructor); with PERRY_FACTS_SABOTAGE=sliceowner the
// result is claimed as a fresh owner and the verify build exits 86.
const ab = new ArrayBuffer(64);
const shared = new Uint8Array(ab, 0, 32);
function loop(r: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < 32; i++) {
    if (i === 10) (ab as any).transfer();
    s = (s * 31 + (r[i] | 0)) >>> 0;
  }
  return s;
}
const F: any = function () {};
F[Symbol.species] = function () {
  return shared;
};
const u = new Uint8Array(32);
for (let i = 0; i < u.length; i++) u[i] = i * 3 + 1;
(u as any).constructor = F;
const r = u.slice();
console.log("C6b", r === shared, loop(r), r.length, shared.length);
