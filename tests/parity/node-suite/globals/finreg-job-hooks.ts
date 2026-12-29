// parity-node-argv: --expose-gc
// A cleanup callback runs outside any async resource: executionAsyncId() and triggerAsyncId() are 0,
// also when a timer or an immediate made the collection. A collector may keep an object for one more
// cycle, so the program collects until every cell ran.
import { executionAsyncId, triggerAsyncId } from "node:async_hooks";
declare function gc(): void;
const ids: string[] = [];
const reg = new FinalizationRegistry<string>((_h) => {
  ids.push(executionAsyncId() + "/" + triggerAsyncId());
});
function setup() {
  for (let i = 0; i < 20; i++) reg.register({ i: i }, "h" + i);
}
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
async function report(from: string) {
  for (let i = 0; i < 40 && ids.length < 20; i++) { await wait(5); gc(); }
  console.log(from, ids.length, [...new Set(ids)].join(" "));
  ids.length = 0;
}
setup();
gc();
await report("start");
setTimeout(() => { setup(); gc(); }, 1);
await wait(20);
await report("timer");
setImmediate(() => { setup(); gc(); });
await wait(20);
await report("immediate");
