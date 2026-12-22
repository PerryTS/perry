// R-DV-KIND-READ does not hold of a replaced `DataView.prototype` get: the
// call is the replacement, whose result is any Number.
const buf = new ArrayBuffer(16);
const dv = new DataView(buf);
const bytes = new Uint8Array(buf);
bytes.fill(200);
const hist = new Int32Array(256);
function tally(v: DataView, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    let b = v.getUint8(i);
    hist[b & 255] += 1;
    s = s + b * 2;
  }
  return s;
}
console.log(tally(dv, 16), hist[200]);
const keep = DataView.prototype.getUint8;
(DataView.prototype as any).getUint8 = function (this: DataView, o: number): number {
  return keep.call(this, o) + 1000.25;
};
console.log(dv.getUint8(4), tally(dv, 16), hist[200], hist[176]);
(DataView.prototype as any).getUint32 = function (): number {
  return -0;
};
console.log(Object.is(dv.getUint32(0), -0), 1 / dv.getUint32(0));
