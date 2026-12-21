// R-DV-READONLY attack A7: the intrinsic `buffer` getter called with
// `this` = the DataView (Object.getOwnPropertyDescriptor(..).get.call(dv))
// returns the view's buffer, which is transferred in the middle of the loop.
// The watch opens at that native getter call only once the model sends a
// getter's `.call` to the native with its receiver (DETACH1 R-GETTER-VALUE,
// 80e2aa0b7c); this fixture lands with that change.
function fill(u: Uint8Array, k: number): void {
  for (let i = 0; i < u.length; i++) u[i] = (i * k + 1) & 255;
}
// A7: the buffer getter called on the DataView, then transferred.
function a7(v: Uint8Array, dv: DataView): number {
  let s = 0;
  for (let i = 0; i < 28; i++) {
    if (i === 5) {
      const g = Object.getOwnPropertyDescriptor(DataView.prototype, "buffer")!.get!;
      (g.call(dv) as any).transfer();
    }
    s = (s * 31 + (v[i] | 0)) >>> 0;
  }
  return s;
}
function show(label: string, ...xs: unknown[]): void {
  console.log(label, xs.join(" "));
}
{
  const u = new Uint8Array(64);
  fill(u, 15);
  const v = u.subarray(8, 40);
  const dv = new DataView(v.buffer, v.byteOffset, 32);
  show("A7", a7(v, dv), v.length);
}

