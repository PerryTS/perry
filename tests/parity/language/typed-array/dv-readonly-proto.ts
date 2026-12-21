// R-DV-READONLY attack A8 (its own file: it replaces a DataView.prototype
// read method for the whole program): a program getUint32 reads
// `this.buffer` and transfers it in the middle of the loop over the view.
function a8(v: Uint8Array, dv: DataView): number {
  let s = 0;
  for (let i = 0; i < 28; i++) {
    if (i === 7) s += dv.getUint32(0);
    s = (s * 31 + (v[i] | 0)) >>> 0;
  }
  return s;
}
const u = new Uint8Array(64);
for (let i = 0; i < u.length; i++) u[i] = (i * 3 + 1) & 255;
const v = u.subarray(8, 40);
const dv = new DataView(v.buffer, v.byteOffset, 32);
const before = a8(v, dv);
(DataView.prototype as any).getUint32 = function (this: DataView, _o: number): number {
  (this.buffer as any).transfer();
  return 0;
};
console.log("A8", before, a8(v, dv), v.length, u.length);
