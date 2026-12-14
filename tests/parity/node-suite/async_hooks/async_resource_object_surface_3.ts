// AsyncResource, AsyncHook and subclasses have Node's ordinary-object surface. The subclass
// prototype chain supplies methods without leaking an own backing field. Keep reflection, identity,
// dispatch and collection stability pinned to Node 26.12.1; pristine main is checked when ...
import { AsyncResource, createHook } from "node:async_hooks";
class MyRes extends AsyncResource { constructor() { super("MYRES"); } }
const sub: any = new MyRes();
const direct: any = new AsyncResource("DIRECT");
const hook: any = createHook({ init() {} });
const idBefore = sub.asyncId();
let sink: any[] = [];
for (let i = 0; i < 200000; i++) { sink.push({ i: i, j: [i, i + 1] }); }
sink = [];
console.log("stable-id", sub.asyncId() === idBefore);
let ran = 0;
sub.runInAsyncScope(() => { ran++; });
direct.runInAsyncScope(() => { ran++; });
console.log("after-gc", ran, typeof direct.asyncId(), typeof hook.enable);
console.log("surface", JSON.stringify(sub), JSON.stringify(direct));
