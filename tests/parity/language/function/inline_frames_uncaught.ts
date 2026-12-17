// R-INLINE-FRAMES: the uncaught-exception report through inlined frames.
function inner(x: number): number {
  if (x > 2) throw new TypeError("uncaught " + x);
  return x;
}
function mid2(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += inner(i);
  return s;
}
console.log(mid2(2));
try {
  mid2(5);
} catch (e) {
  console.log(e);
}
mid2(5);
