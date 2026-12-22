// Both parameters hold the one allocation, so the region tests their byte
// spans and runs the original loop. The negative control `ownersep` gives
// every binding an allocation of its own: the region would read `src`
// under a no-alias scope while `dst` stores into it.
function shift(dst: Float64Array, src: Float64Array, n: number): void {
  for (let i = 1; i < n; i++) dst[i] = src[i - 1] + 1;
}
const a = new Float64Array(8);
shift(a, a, 8);
console.log(a.join(","));
