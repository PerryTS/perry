// AsyncResource, AsyncHook and subclasses have Node's ordinary-object surface. The subclass
// prototype chain supplies methods without leaking an own backing field. Keep reflection, identity,
// dispatch and collection stability pinned to Node 26.12.1; pristine main is checked when ...
import { AsyncResource } from "node:async_hooks";
const plain: any = { kept: 1 };
console.log("miss-plain", plain.absent === undefined, plain.__perryAsyncResourceBacking === undefined);
const res: any = new AsyncResource("PROBE");
console.log("miss-resource", res.absent === undefined, typeof res.asyncId());
console.log("linked", typeof AsyncResource, plain.kept);
