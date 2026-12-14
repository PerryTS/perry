// parity-node-argv: --expose-gc
// A cleanup callback runs outside any async resource: executionAsyncId() and triggerAsyncId() are 0.
import { executionAsyncId, triggerAsyncId } from "node:async_hooks";
declare function gc(): void;
const ids: string[] = [];
const reg = new FinalizationRegistry<string>((_h) => {
  ids.push(executionAsyncId() + "/" + triggerAsyncId());
});
(function setup() {
  for (let i = 0; i < 3; i++) reg.register({ i: i }, "h" + i);
})();
gc();
setTimeout(() => {
  console.log("ids " + ids.join(","));
}, 50);
