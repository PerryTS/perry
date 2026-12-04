// node keeps on()/once() and addEventListener() listeners of a MessagePort in
// ONE list (NodeEventTarget kEvents): registration order, shared dedupe,
// eventNames() in first-registration order, emptied types dropped.
import { MessageChannel } from "node:worker_threads";
const { port1, port2 } = new MessageChannel();
const log = (...a: unknown[]) => console.log(...a);
const kind = (v: unknown) => (typeof v === "object" && v !== null ? v.constructor.name : String(v));
log("init", JSON.stringify(port1.eventNames()), port1.listenerCount("newListener"), port1.listenerCount("removeListener"), port1.listenerCount("message"));
const f = (d: unknown) => log("f", kind(d));
port1.on("message", f);
port1.on("message", f);
log("dedupe", port1.listenerCount("message"));
port1.addEventListener("message", (e: MessageEvent) => log("web1", kind(e), e.data));
port1.on("message", (d: unknown) => log("node2", kind(d)));
port1.addEventListener("message", (e: MessageEvent) => log("web2", e.data));
port1.onmessage = (e: MessageEvent) => log("onmessage", e.data);
port1.once("message", (d: unknown) => log("once", kind(d)));
log("names", JSON.stringify(port1.eventNames()), port1.listenerCount("message"));
const h = () => {};
port1.addEventListener("foo", h);
port1.on("close", () => {});
port1.addEventListener("bar", h);
port1.removeEventListener("foo", h);
log("names2", JSON.stringify(port1.eventNames()));
port1.addEventListener("foo", h);
log("names3", JSON.stringify(port1.eventNames()));
port1.dispatchEvent(new MessageEvent("message", { data: 7 }));
log("emit", port1.emit("message", 9), port1.emit("nothing", 1));
port2.postMessage(1);
setTimeout(() => {
  const g = (e: unknown) => log("g", kind(e));
  port1.addEventListener("message", g);
  port1.off("message", g);
  port1.off("message", f);
  log("afteroff", port1.listenerCount("message"));
  port1.removeAllListeners("foo");
  log("names4", JSON.stringify(port1.eventNames()));
  port1.onmessage = null;
  log("inert", JSON.stringify(port1.eventNames()), port1.listenerCount("message"));
  port1.removeAllListeners();
  log("names5", JSON.stringify(port1.eventNames()), port1.listenerCount("newListener"));
  port1.close();
}, 50);
