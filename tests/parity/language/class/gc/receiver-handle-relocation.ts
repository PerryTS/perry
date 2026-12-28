// parity-env: PERRY_GC_SCHEDULE_SEED=41
// The run receiver handle (`class_guard_memo`): a straight-line run of field
// reads of one class receiver shares a managed handle, `receiver - bias` as a
// `ptr addrspace(1)` derived from the receiver's root. It is the derived GC
// reference with a nonzero offset from its base. When a read of the run misses
// (here `y` is an accessor on some instances), the miss calls into the runtime
// and the getter runs user code that allocates and reaches loop safepoints, so
// a collection moves the receiver while the handle is live across that call.
// The collector must rewrite the derived slot with its base; later reads of
// the run then see the moved receiver. `V`'s heritage is an expression the
// program does not resolve, so `V` has no family layout and its reads take
// the predicted-shape path that shares the handle. (Fields written out: node
// runs this file with types stripped, which has no parameter properties.)
function base() { return class {}; }
class V extends base() {
  x: number;
  y: number;
  z: number;
  constructor(x: number, y: number, z: number) { super(); this.x = x; this.y = y; this.z = z; }
}
function churn(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { const a = [i, { k: i }, "s" + i]; s += a.length; }
  return s;
}
function sum(v: V): number {
  const a = v.x;
  const b = v.y;
  const c = v.z;
  return a + b + c + v.x + v.z;
}
let total = 0;
for (let i = 0; i < 3000; i++) {
  const v = new V(i, i + 1, i + 2);
  if (i % 3 === 0) {
    const y = i * 2;
    Object.defineProperty(v, "y", { get() { churn(8); return y; } });
  }
  total += sum(v);
}
console.log(total);
