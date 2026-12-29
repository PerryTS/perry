// `length` stays the intrinsic while a typed array owns a property of another
// name or has its ArrayBuffer materialized (`subarray`).
function sum(d: Uint8Array): number {
  let n = 0;
  for (let i = 0; i < d.length; i++) n += d[i];
  return n;
}
function sumF(d: Float32Array): number {
  let n = 0;
  for (let i = 0; i < d.length; i++) n += d[i];
  return n;
}
for (const seed of [1, 3, 4]) {
  const bytes = new Uint8Array(16);
  bytes[3] = seed;
  console.log(bytes.subarray(2).length, bytes.subarray(2).subarray(1).length, sum(bytes));
  const named = new Uint8Array(16);
  named[5] = seed;
  (named as any).note = seed;
  console.log((named as any).note, sum(named));
  const floats = new Float32Array(16);
  floats[2] = seed / 2;
  console.log(floats.subarray(2).length, sumF(floats));
}
