// R-INLINE-FRAMES: an inlined body that may throw allocates while the caller
// holds live objects across the call.
function f7(n: number): number {
  const keep: number[][] = [];
  function mk(i: number): number[] {
    if (i < 0) throw new Error("x");
    return [i, i + 1, i + 2];
  }
  let s = 0;
  for (let i = 0; i < n; i++) {
    const a = mk(i);
    const b = mk(i + 1);
    keep.push(a);
    s += a[2] + b[0];
    if (keep.length > 100) keep.shift();
  }
  return s + keep.length + keep[50][1];
}
console.log(f7(200000));
