// parity-node-argv: --expose-gc
// EXITSPIN1 fixture: delivering the cleanup jobs of a FinalizationRegistry must take time linear in
// (jobs + cells). 100k cells whose targets die (each target is also a WeakMap key whose value points
// back at it, and has a WeakRef, as in gchostile's weak phase).
// Pass: prints "END" and the process exits within the harness timeout (10 s).
// Today (perry 1e1de2f071) the process spins after "END" in the post-main microtask drain, removing
// one cell per job by rebuilding the registry's whole cell array, and its RSS grows without bound.
let fin = 0;
const reg = new FinalizationRegistry<number>((_h) => {
  fin++;
});
const wm = new WeakMap<object, object>();
let ref: WeakRef<object> | null = null;
for (let i = 0; i < 100000; i++) {
  const o = { i: i, pad: [i, i + 1] };
  reg.register(o, i);
  wm.set(o, { self: o });
  ref = new WeakRef(o);
}
console.log("END " + (ref !== null) + " " + (fin >= 0));
