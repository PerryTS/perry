// Regression test for #5591: the `js_native_call_method` recursion-depth guard leaked across
// thrown-and-caught exceptions.
const u = new Uint8Array([10, 20]);

// Throw-and-catch through method dispatch far more than the old depth cap
// (512) times. Each `.every(NaN)` must throw a TypeError (NaN is not callable);
// with the pre-fix depth leak the throws stopped firing partway through.
let caught = 0;
for (let i = 0; i < 2000; i++) {
  try {
    (u as any).every(NaN);
  } catch (e) {
    if (!(e instanceof TypeError)) throw e;
    caught++;
  }
}
console.log("caught=" + caught);

// After the loop, method dispatch must STILL work — both the throwing path and
// ordinary value-returning calls. Pre-fix, the guard was wedged and these
// returned the empty null-object fallback (no throw / wrong value).
let stillThrows = false;
try {
  (u as any).every(NaN);
} catch (e) {
  if (!(e instanceof TypeError)) throw e;
  stillThrows = true;
}
console.log("stillThrows=" + stillThrows);

// A valid callback must still iterate and compute correctly.
console.log("every=" + (u as any).every((x: number) => x >= 10));
console.log("map=" + Array.from((u as any).map((x: number) => x + 1)).join(","));
console.log("len=" + (u as any).length);
