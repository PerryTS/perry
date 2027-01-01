// parity-node-argv: --expose-gc
// The entry frame stays on the stack while the event loop runs: what the
// program body gave up must not stay reachable through that frame.
declare const gc: () => void;

const refs: { [kind: string]: WeakRef<object> } = {};

let pushed: { id: number }[] | null = [];
for (let i = 0; i < 20000; i++) pushed.push({ id: i });
refs.pushed = new WeakRef(pushed[10000]);

let keyed: Map<number, { id: number }> | null = new Map();
for (let i = 0; i < 20000; i++) keyed.set(i, { id: i });
refs.keyed = new WeakRef(keyed.get(10000)!);

let linked: { id: number; next: any } | null = null;
for (let i = 0; i < 20000; i++) linked = { id: i, next: linked };
refs.linked = new WeakRef(linked!.next.next);

console.log(pushed.length, keyed.size, linked!.id);
pushed = null;
keyed = null;
linked = null;

let rounds = 0;
const timer = setInterval(() => {
  gc();
  if (++rounds < 5) return;
  clearInterval(timer);
  for (const kind in refs) console.log(kind, "released", refs[kind].deref() === undefined);
}, 5);
