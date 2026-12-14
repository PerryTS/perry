// AsyncResource, AsyncHook and subclasses have Node's ordinary-object surface. The subclass
// prototype chain supplies methods without leaking an own backing field. Keep reflection, identity,
// dispatch and collection stability pinned to Node 26.12.1; pristine main is checked when ...
import { AsyncResource, createHook } from "node:async_hooks";
class MyRes extends AsyncResource { constructor() { super("MYRES"); } }
const AR: any = AsyncResource;
const sub: any = new MyRes();
const direct: any = new AsyncResource("DIRECT");
const hook: any = createHook({ init() {} });
console.log("sub-keys", JSON.stringify(Object.keys(sub)));
console.log("sub-gopn", JSON.stringify(Object.getOwnPropertyNames(sub).sort()));
console.log("sub-json", JSON.stringify(sub));
console.log("direct-keys", JSON.stringify(Object.keys(direct)));
console.log("direct-json", JSON.stringify(direct));
console.log("hook-json", JSON.stringify(hook));
console.log("nested", JSON.stringify({ a: direct, b: hook }));
console.log("proto-chain", Object.getPrototypeOf(MyRes.prototype) === AR.prototype);
console.log("instanceof", sub instanceof AsyncResource, sub instanceof MyRes, direct instanceof AsyncResource);
console.log("typeof", typeof sub, typeof direct, typeof hook);
console.log("asyncId", typeof sub.asyncId(), typeof direct.asyncId());
console.log("trigger", typeof sub.triggerAsyncId());
let ran = 0;
sub.runInAsyncScope(() => { ran++; });
direct.runInAsyncScope(() => { ran++; });
console.log("runInAsyncScope", ran);
console.log("bind", typeof sub.bind(() => 1));
hook.enable(); hook.disable();
console.log("hook-methods", typeof hook.enable, typeof hook.disable);
console.log("identity", sub === sub, direct === new AsyncResource("OTHER"));
const m = new Map<any, number>([[direct, 1], [hook, 2]]);
console.log("map", m.size, m.get(direct), m.get(hook));
