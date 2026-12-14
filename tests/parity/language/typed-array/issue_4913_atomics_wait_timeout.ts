// Regression test for #4913 (Stage 2): `Atomics.wait`/`notify`/`waitAsync` must really block and
// wake across `perry/thread` agents over a shared `SharedArrayBuffer`, instead of the pre-fix
// non-blocking fakes (`wait` always `"timed-out"`, `notify` always `0`, `waitAsync` resolves ...
// `Atomics.wait` with a matching value and no notifier must actually block for ~the timeout (then
// return `"timed-out"`). Pre-fix it returned instantly.
const sab = new SharedArrayBuffer(4);
const a = new Int32Array(sab);
const t0 = Date.now();
const r = Atomics.wait(a, 0, 0, 120);
const elapsed = Date.now() - t0;
console.log("result", r);
console.log("blocked", elapsed >= 100);
