// parity-gc: stress
// The first hook stops the second one while both are being run: what is left
// of the run may not call a function that nothing holds any more.
import { promiseHooks } from "node:v8";
const long = (c: string, i: number) => c.repeat(40) + i;
const seen: string[] = [];
let kept: string[] = [];
let stopSecond: (() => void) | undefined;
const stopFirst = promiseHooks.createHook({
  before() {
    if (!stopSecond) return;
    stopSecond();
    stopSecond = undefined;
    kept = [];
    for (let i = 0; i < 64; i++) kept.push(long("z", i));
    seen.push("first");
  },
});
const second = (tag: string) => promiseHooks.createHook({ before: () => void seen.push(tag) });
stopSecond = second(long("s", 2));
await Promise.resolve().then(() => 1);
stopFirst();
console.log(seen.join(" "), kept.length);
