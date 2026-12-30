// parity-gc: stress
// An async hook runs before the callback of a timer. The entry has left the
// queue by then, so the arguments of the timer are the runtime's to hold.
import { createHook } from "node:async_hooks";
const long = (c: string, i: number) => c.repeat(40) + i;
let kept: string[] = [];
const hook = createHook({
  before() {
    kept = [];
    for (let i = 0; i < 64; i++) kept.push(long("z", i));
  },
}).enable();
setTimeout((a: string, b: { text: string }) => console.log("timeout", a, b.text), 1, long("a", 1), { text: long("b", 2) });
setImmediate((a: string, b: { text: string }) => console.log("immediate", a, b.text), long("c", 3), { text: long("d", 4) });
setTimeout(() => {
  hook.disable();
  console.log(kept.length);
}, 20);
