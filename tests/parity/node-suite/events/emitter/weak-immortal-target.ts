// parity-node-argv: --expose-gc
// A runtime symbol a program can read (node's kCapture key on
// EventEmitter.prototype) is a cell of the realm image: it is never
// collected, so a full collection must not clear it as a WeakRef target or a
// WeakMap / WeakSet key, and its FinalizationRegistry callback never runs.
import { EventEmitter } from "node:events";
declare function gc(): void;

function churn(count: number): void {
  let junk: any[] = [];
  for (let i = 0; i < count; i++) {
    junk.push({ i, payload: "weak-immortal-" + i });
    if (junk.length > 64) junk = [];
  }
}

const kCapture = Object.getOwnPropertySymbols(EventEmitter.prototype).find(
  (s) => s.description === "kCapture",
)!;
console.log("kCapture:", typeof kCapture, Symbol.keyFor(kCapture));

const targets: [string, any][] = [
  ["kCapture", kCapture],
  ["Object.prototype", Object.prototype],
  ["Math", Math],
  ["Array.prototype.push", Array.prototype.push],
];

const cleanup: string[] = [];
const registry = new FinalizationRegistry((held: string) => {
  cleanup.push(held);
});
const refs: WeakRef<any>[] = [];
const map = new WeakMap<any, { name: string }>();
const set = new WeakSet<any>();

(function setup() {
  for (const [name, target] of targets) {
    refs.push(new WeakRef(target));
    // The value is reachable only through its entry.
    map.set(target, { name });
    set.add(target);
    registry.register(target, name);
  }
})();

for (let i = 0; i < 6; i++) {
  churn(50_000);
  gc();
  await Promise.resolve();
}
await new Promise((r) => setTimeout(r, 10));

for (let i = 0; i < targets.length; i++) {
  const [name, target] = targets[i];
  console.log(
    name,
    "deref:", refs[i].deref() === target,
    "map:", map.get(target)?.name, map.has(target),
    "set:", set.has(target),
  );
}
console.log("cleanup:", cleanup.join(",") || "none");
