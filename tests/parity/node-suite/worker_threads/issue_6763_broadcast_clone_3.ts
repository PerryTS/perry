// Focused worker_threads regressions from the #6763 parity umbrella. These assertions keep the
// already-fixed increments in the normal integration suite instead of relying only on the full Node
// differential run.
import { MessageChannel } from "node:worker_threads";

const { port1, port2 } = new MessageChannel();
console.log("initial", port1.hasRef());

const listener = () => {};
port1.on("message", listener);
console.log("listener", port1.hasRef(), port1.listenerCount("message"));
console.log("unref", port1.unref(), port1.hasRef());
console.log("ref", port1.ref(), port1.hasRef());
port1.off("message", listener);
console.log("removed", port1.hasRef(), port1.listenerCount("message"));

port1.onmessage = () => {};
console.log("handler", port1.hasRef(), port1.listenerCount("message"));
(port1 as any).onmessage = { not: "callable" };
console.log("cleared", port1.hasRef(), port1.listenerCount("message"));
port1.onmessage = () => {};
port1.ref();
port1.onmessage = null;
console.log("handler removed", port1.hasRef(), port1.listenerCount("message"));

port2.ref();
console.log("peer refed", port2.hasRef());
port1.close();
console.log("closed", port1.hasRef(), port2.hasRef());
