// Views of a resizable ArrayBuffer and a growable SharedArrayBuffer change
// length without a detach: a length-tracking view follows the buffer, a
// fixed-length view goes out of bounds (length 0, reads `undefined`, stores
// dropped) when the buffer shrinks below it and comes back when it grows.
// Views of a given buffer carry no birth length, so no fixed length may be
// assumed for them. Buffers of 8 bytes and 8 KiB, directly and from an async
// function; a transfer of the resizable buffer detaches both views.
function sum(v: any, n: number) {
  let u = 0, s = 0;
  for (let i = 0; i < n; i++) { if (v[i] === undefined) u++; else s += v[i]; }
  return `undef ${u} sum ${s}`;
}
function fill(v: any, n: number, x: number) {
  for (let i = 0; i < n; i++) v[i] = x;
}
function resizable(n: number) {
  const rab = new (ArrayBuffer as any)(n, { maxByteLength: n * 2 });
  const track = new Uint8Array(rab);
  const fixed = new Uint8Array(rab, 0, n);
  const f64 = new Float64Array(rab, 0, n / 8);
  fill(track, n, 1);
  console.log("rab", n, track.length, fixed.length, f64.length, sum(track, n), sum(fixed, n));
  rab.resize(n * 2);
  fill(track, n * 2, 2);
  console.log("grown", track.length, fixed.length, f64.length, sum(track, n * 2), sum(fixed, n));
  rab.resize(n / 2);
  console.log("shrunk", track.length, fixed.length, f64.length, sum(track, n), sum(fixed, n), sum(f64, n / 8));
  fill(fixed, n, 3);
  fill(track, n, 4);
  console.log("shrunk stores", track[0], track[n / 2], fixed[0], sum(track, n));
  rab.resize(n);
  console.log("back", track.length, fixed.length, sum(fixed, n), f64.length);
  const moved = rab.transfer();
  console.log("transferred", moved.byteLength, track.length, fixed.length, sum(track, 4), sum(fixed, 4));
  fill(fixed, 4, 9);
  console.log("detached store", fixed[0], track[0]);
  return "";
}
function growable(n: number) {
  const g = new (SharedArrayBuffer as any)(n, { maxByteLength: n * 2 });
  const track = new Uint8Array(g);
  const fixed = new Uint8Array(g, 0, n / 2);
  fill(track, n, 1);
  console.log("gsab", n, track.length, fixed.length, sum(track, n * 2), sum(fixed, n));
  g.grow(n * 2);
  fill(track, n * 2, 2);
  console.log("grown", track.length, fixed.length, sum(track, n * 2), sum(fixed, n), track[n * 2 - 1] + 1);
  return "";
}
const run = async (f: () => string) => f();
for (const n of [8, 8192]) {
  resizable(n);
  await run(() => resizable(n));
  growable(n);
  await run(() => growable(n));
}
