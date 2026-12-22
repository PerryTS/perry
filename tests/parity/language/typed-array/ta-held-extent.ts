// The PERRY_VERIFY_FACTS witness of held typed-array extents
// (expr/held_extent.rs): a held owner, a held view, and a view over an
// ArrayBuffer the program transfers in the middle of the loop that reads it.
// The last one is never proven; under PERRY_FACTS_SABOTAGE=taelement it is,
// and the verify build must exit 86 at the first read after the transfer.
function mix(v: Uint8Array, ab: ArrayBuffer | null, cut: number): number {
  let s = 0;
  for (let i = 0; i < 32; i++) {
    if (i === cut && ab !== null) ab.transfer();
    s = (s * 31 + (v[i] | 0) + (v[31 - i] | 0)) >>> 0;
  }
  return s;
}
function fill(v: Uint8Array, k: number): void {
  for (let i = 0; i < v.length; i++) v[i] = (i * k + 3) & 255;
}

const u = new Uint8Array(64);
fill(u, 7);
console.log("owner", mix(u, null, -1), u.length);

const w = new Uint8Array(64);
fill(w, 11);
const wv = w.subarray(8, 40);
console.log("view", mix(wv, null, -1), wv.length, wv.byteOffset);

const ab = new ArrayBuffer(64);
const t = new Uint8Array(ab, 16, 32);
fill(t, 13);
console.log("transfer", mix(t, ab, 9), t.length, ab.byteLength);
