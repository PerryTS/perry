// parity-gc: stress
// A listener removes the ones after it and drops the last references to them.
// The dispatch walks its copy of the list, which must keep the removed records
// alive to see that they are removed.
import { setMaxListeners } from "node:events";

setMaxListeners(0); // Node warns about more than ten listeners.
const target = new EventTarget();
const log: string[] = [];
const later: ((event: Event) => void)[] = [];
for (let i = 0; i < 8; i++) {
  const text = ["later", String(i)].join(" ");
  later.push(() => log.push(text));
}
const objects = later.map((listener) => ({ handleEvent: listener }));

target.addEventListener("tick", () => {
  log.push("first");
  for (let i = 0; i < 8; i++) {
    if (i % 4 === 3) continue;
    target.removeEventListener("tick", later[i]!);
    target.removeEventListener("tick", objects[i]!);
  }
  later.length = 0;
  objects.length = 0;
  const filler: unknown[] = [];
  for (let i = 0; i < 300; i++) {
    filler.push([i, { i }], { callback: () => log.push("wrong"), once: false, removed: false });
  }
  log.push(`filler ${filler.length}`);
});
for (let i = 0; i < 8; i++) {
  target.addEventListener("tick", later[i]!);
  target.addEventListener("tick", objects[i]!);
}
target.dispatchEvent(new Event("tick"));
target.dispatchEvent(new Event("tick"));
console.log(log.join("\n"));

// The same with one-time listeners and a signal that removes them.
const controller = new AbortController();
const once = new EventTarget();
once.addEventListener("tock", () => {
  log.push("abort");
  controller.abort();
});
for (let i = 0; i < 6; i++) {
  const text = ["signalled", String(i)].join(" ");
  once.addEventListener("tock", () => log.push(text), { signal: controller.signal, once: i % 2 === 0 });
}
log.length = 0;
once.dispatchEvent(new Event("tock"));
once.dispatchEvent(new Event("tock"));
console.log(log.join("\n"));
