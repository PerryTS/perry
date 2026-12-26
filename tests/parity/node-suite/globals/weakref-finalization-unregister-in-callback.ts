// parity-node-argv: --expose-gc
// A cleanup callback that unregisters most of a large registry leaves it able
// to find the tokens registered afterwards.
const T = { t: 1 };
const U = { u: 1 };
let calls = 0;
const kept: object[] = [];
let fromCallback: any = null;
const registry = new FinalizationRegistry(() => {
  calls++;
  if (calls === 40) fromCallback = registry.unregister(T);
});
function fill() {
  for (let i = 0; i < 60; i++) {
    const o = { i };
    kept.push(o);
    if (i < 50) registry.register(o, i, T);
    else registry.register(o, i);
  }
  for (let i = 0; i < 40; i++) registry.register({ i }, i);
}
fill();
console.log(registry.unregister({}));
let rounds = 0;
function step() {
  if (calls < 40 && rounds++ < 50) {
    (globalThis as any).gc();
    setTimeout(step, 5);
    return;
  }
  console.log("calls", calls, "from callback", fromCallback);
  for (let i = 0; i < 5; i++) {
    const o = { i };
    kept.push(o);
    registry.register(o, i, U);
  }
  for (let i = 0; i < 40; i++) {
    const o = { i };
    kept.push(o);
    registry.register(o, i);
  }
  console.log("unregister", registry.unregister(U), registry.unregister(U));
  console.log(kept.length);
}
setTimeout(step, 5);
