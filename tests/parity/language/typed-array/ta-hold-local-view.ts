// R-TA-HOLD-LOCAL: a local subarray / offset view of an owner (never held:
// R-TA-VIEW) next to a local owner of the same kind; writes through the view
// land in the owner at the view offset.
function run(n: number): string {
  const owner: any = new Uint8Array(128);
  for (let q = 0; q < 128; q++) owner[q] = q;
  var view: any = owner.subarray(16, 80);
  var view2: any = new Uint8Array(owner.buffer, 5, 40);
  var s = 0;
  for (var i = 0; i < n; i++) {
    view[i % 64] = (view[(i * 3) % 64] + i) & 255;
    view2[i % 40] = (view2[(i * 7) % 40] ^ i) & 255;
    owner[i & 127] = (owner[(i * 5) & 127] + 1) & 255;
    s = (s * 3 + view[(i * 11) % 64] + owner[(i * 13) & 127]) | 0;
  }
  let t = 0;
  for (let q = 0; q < 128; q++) t = (t * 31 + owner[q]) | 0;
  return s + " " + t + " " + view.length + " " + view2.byteOffset;
}
console.log("view", run(1000));
