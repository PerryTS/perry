// parity-env: PERRY_GC_SCHEDULE_SEED=41 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0
// Scope-backed array bindings must update the scope slot after splice changes
// the array head. Exercise both the specialized and generic method paths.
function typed() {
  let items = [1, 2, 3];
  let count = 4;
  function read() { return `${items.join(',')}:${count}`; }
  function change() {
    items.splice(1, 1, 8, 9);
    count++;
    return read();
  }
  return { read, change };
}
function generic() {
  let items: any = [1, 2, 3];
  let count = 4;
  function read() { return `${items.join(',')}:${count}`; }
  function change() {
    items.splice(1, 1, 8, 9);
    count++;
    return read();
  }
  return { read, change };
}
for (const create of [typed, generic]) {
  const state = create();
  const before = state.read();
  const after = state.change();
  const witnesses = [];
  for (let i = 0; i < 16; ++i) witnesses.push({ value: state.read() });
  if (witnesses.some(w => w.value !== after)) throw new Error("stale scope");
  console.log(before, after, state.read());
}
