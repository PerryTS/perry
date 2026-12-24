// A module with a top-level `await` stores its declarations' values from a step
// of its body. A typed array stored once is read directly for the rest of that
// step; every case below ends that, or must never have started it.
const tick = () => Promise.resolve(1);

// Read in the step that stores it, then in the next one.
await tick();
const plain = new Uint8Array(16);
for (let i = 0; i < 16; i++) plain[i] = i * 3;
let sum = 0;
for (let i = 0; i < 16; i++) sum += plain[i];
await tick();
for (let i = 0; i < 16; i++) sum += plain[i];
console.log("steps", sum, plain.length);

// Detached by a closure in the middle of a loop.
const cut = new Uint8Array(16);
const detach = () => (cut.buffer as any).transfer();
for (let i = 0; i < 16; i++) cut[i] = 7;
let kept = 0;
let gone = 0;
for (let i = 0; i < 16; i++) {
  if ((cut[i] as any) === undefined) gone++;
  else kept += cut[i];
  if (i === 7) detach();
}
console.log("closure", kept, gone, cut.length);

// Detached by the body itself, between two loops and on a loop's back edge.
const late = new Uint8Array(16);
for (let i = 0; i < 16; i++) late[i] = 7;
const moved = new Uint8Array((late.buffer as any).transfer());
let missing = 0;
for (let i = 0; i < 16; i++) {
  if ((late[i] as any) === undefined) missing++;
  late[i] = 1;
}
console.log("transfer", missing, late.length, moved[15]);
const looped = new Uint8Array(16);
looped[2] = 5;
let rounds = "";
for (let k = 0; k < 3; k++) {
  let s = 0;
  for (let i = 0; i < 16; i++) s += (looped[i] as any) === undefined ? 100 : looped[i];
  rounds += s + ",";
  if (k === 1) structuredClone(looped, { transfer: [looped.buffer] } as any);
}
console.log("back edge", rounds, looped.length);

// Bound again by a closure.
let bound = new Uint8Array(16);
const first = bound;
for (let i = 0; i < 16; i++) bound[i] = 1;
const rebind = () => {
  bound = new Uint8Array(16);
  bound[0] = 50;
};
let seen = 0;
for (let i = 0; i < 16; i++) {
  seen += bound[i];
  if (i === 3) rebind();
}
bound[1] = 3;
console.log("rebound", seen, bound[0], bound[1], first[0], first[1]);

// A store that a throw skips, and one that a throw follows.
let log = "";
try {
  if (sum > 0) throw new Error("early");
  var skipped = new Uint8Array(16);
  skipped[0] = 5;
} catch (e: any) {
  log += e.message + typeof skipped!;
}
try {
  var stored = new Uint8Array(16);
  for (let i = 0; i < 16; i++) stored[i] = 3;
  throw new Error("late");
} catch {
  let s = 0;
  for (let i = 0; i < 16; i++) s += stored![i];
  log += "," + s;
}
await tick();
for (let i = 0; i < 16; i++) sum += stored![i];
console.log("try", log, sum);

// A view of storage that shrinks.
const store = new (ArrayBuffer as any)(16, { maxByteLength: 64 });
const tracking = new Uint8Array(store);
for (let i = 0; i < 16; i++) tracking[i] = i;
store.resize(8);
let holes = 0;
for (let i = 0; i < 16; i++) if ((tracking[i] as any) === undefined) holes++;
console.log("resized", holes, tracking.length);

export {};
