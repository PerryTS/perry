// R-INLINE-FRAMES: deep recursion through a frame that holds an inlined
// callee still throws RangeError.
function deep(n: number): number {
  return step(n) + 1;
}
function step(n: number): number {
  if (n < -5) throw new Error("never");
  return n <= 0 ? 0 : deep(n - 1);
}
try {
  deep(1e7);
  console.log("no overflow");
} catch (e: any) {
  console.log(e instanceof RangeError, e.name);
}
