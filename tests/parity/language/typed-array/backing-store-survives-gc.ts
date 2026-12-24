// A typed array's backing ArrayBuffer is materialized lazily and recorded only in
// a side table, so the collector must trace it from there: `subarray` builds its
// view from that backing, and a swept one yields a view of the wrong length.

const a = new Int32Array(17);

if (a.subarray(0, 11).length !== 11) {
  throw new Error("subarray is broken before any collection");
}

for (let round = 0; round < 5; round++) {
  if (typeof gc === "function") {
    gc();
    gc();
  }
  for (let i = 0; i < 5000; i++) {
    const junk = { x: i, y: [i] };
  }
  if (typeof gc === "function") gc();

  const len = a.subarray(0, 11).length;
  if (len !== 11) {
    throw new Error(`round ${round}: subarray(0, 11).length = ${len}, expected 11`);
  }

  const buffer = a.buffer;
  if (!buffer || buffer.byteLength !== 68) {
    throw new Error(
      `round ${round}: a.buffer.byteLength = ${buffer && buffer.byteLength}, expected 68`,
    );
  }

  // The view must still alias the array, not a fresh copy.
  const view = a.subarray(0, 4);
  view[0] = 4242;
  if (a[0] !== 4242) {
    throw new Error(`round ${round}: subarray stopped aliasing (a[0] = ${a[0]})`);
  }
  a[0] = 0;
}

console.log("typed-array backing survived GC");
