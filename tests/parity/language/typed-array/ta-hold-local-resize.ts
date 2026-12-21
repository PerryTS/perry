// R-TA-HOLD-LOCAL over a resizable ArrayBuffer: the length-tracking local
// changes length when the buffer shrinks or grows through a valueOf (a runtime
// call) inside the loop; the held pair (if any) is recomputed, reads past the
// new end are undefined and stores there are dropped, as in node.
function run(n: number, shrinkAt: number, growAt: number): string {
  const ab = new (ArrayBuffer as any)(64, { maxByteLength: 256 });
  var u: any = new Uint8Array(ab);
  var s = 0, miss = 0;
  const p: any = { valueOf() { ab.resize(16); return 1; } };
  const g: any = { valueOf() { ab.resize(200); return 2; } };
  for (var i = 0; i < n; i++) {
    const v = i === shrinkAt ? +p : i === growAt ? +g : 0;
    u[(i * 3) & 63] = (i + v) & 255;
    const r = u[(i * 7) % 100];
    if (r === undefined) miss++; else s = (s * 3 + r) | 0;
  }
  return s + " " + miss + " " + u.length + " " + ab.byteLength;
}
console.log("resize", run(300, 40, 200));
console.log("resize none", run(100, -1, -1));
