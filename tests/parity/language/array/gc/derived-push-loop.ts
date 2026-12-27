// parity-env: PERRY_GC_SCHEDULE_SEED=41
// Derived-pointer fixture for rewrite-statepoints-for-gc after the optimizer
// (the GC owner's push loop). `f` reads `a[i]` before and after `out.push`,
// whose growth allocates. `a` is born young each round, so a collection at a
// safepoint of the loop (the back-edge poll, the push's growth) moves its
// element storage. Any element address or unboxed bits of `a` (or of `out`)
// computed before such a safepoint and used after it would read the old copy;
// the loop must re-derive them from the relocated roots.
function f(a: number[], out: { v: number }[]): number {
  let s = 0;
  for (let i = 0; i < a.length; i++) {
    s += a[i];
    out.push({ v: i });
    s += a[i] + out[i].v;
  }
  return s;
}
function make(n: number, k: number): number[] {
  const a: number[] = [];
  for (let i = 0; i < n; i++) a.push(i * k + 1);
  return a;
}
let total = 0;
for (let r = 0; r < 120; r++) {
  const out: { v: number }[] = [];
  total += f(make(256 + r, r), out) + out.length;
}
console.log(total);
