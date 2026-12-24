// The view of the only store beside constants and parameters that hold the same array, and then it is detached or transferred.
export {};
function sum(a: Uint8Array, n: number): number { let s = 0; for (let r = 0; r < 2; r++) for (let i = 0; i < n; i++) s += a[i] ?? 1000; return s; }
function fill(a: Uint8Array, v: number) { for (let r = 0; r < 2; r++) for (let i = 0; i < 128; i++) a[i] = v + i + r; }
function take(a: ArrayBufferLike): Uint8Array { return new Uint8Array(structuredClone(a as ArrayBuffer, { transfer: [a as ArrayBuffer] })); }
await Promise.resolve();
const kept = new Uint8Array(128);
const gone = new Uint8Array(128);
const big = new Uint8Array(100000);
fill(kept, 1); fill(gone, 2); fill(big, 3);
let s = 0;
for (let i = 0; i < 128; i++) s += kept[i] + gone[i] + big[i];
console.log("live", s, sum(kept, 128), sum(gone, 128), sum(big, 100000));
{
  const alias = gone;
  const same = kept;
  s = 0;
  for (let r = 0; r < 2; r++) for (let i = 0; i < 128; i++) { alias[i] = r + i; s += gone[i] + same[i]; }
  console.log("alias", s, alias[5], gone[5]);
  const moved = take(alias.buffer);
  s = 0;
  for (let i = 0; i < 128; i++) s += (gone[i] ?? 7) + (alias[i] ?? 9) + moved[i] + kept[i];
  console.log("moved", s, gone.length, alias.length, moved.length, gone[0], alias[0]);
  gone[0] = 77; alias[1] = 78;
  console.log("dead store", gone[0], alias[1], moved[0], moved[1], sum(gone, 128), sum(alias, 128));
}
for (let r = 0; r < 3; r++) {
  s = 0;
  for (let i = 0; i < 100000; i++) s += big[i] ?? 1;
  console.log("round", r, s, big.length, sum(big, 128));
  if (r === 1) { const other = (big.buffer as ArrayBuffer).transfer(); console.log("other", other.byteLength); }
}
await Promise.resolve();
s = 0;
for (let i = 0; i < 128; i++) s += kept[i] + (gone[i] ?? 1) + (big[i] ?? 1);
console.log("next step", s, kept.length, gone.length, big.length);
