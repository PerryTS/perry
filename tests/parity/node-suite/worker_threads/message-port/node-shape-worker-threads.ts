import { MessageChannel, MessagePort } from "node:worker_threads";
const ch = new MessageChannel();
const p1 = ch.port1, p2 = ch.port2;
console.log("chan own", JSON.stringify(Object.getOwnPropertyNames(ch)), Object.getPrototypeOf(ch) === MessageChannel.prototype);
console.log("port own", JSON.stringify(Object.getOwnPropertyNames(p1)), Object.getPrototypeOf(p1) === MessagePort.prototype);
console.log("proto own", JSON.stringify(Object.getOwnPropertyNames(MessagePort.prototype).sort()));
const ntp = Object.getPrototypeOf(MessagePort.prototype);
console.log("node proto own", JSON.stringify(Object.getOwnPropertyNames(ntp).filter(n => n !== "constructor").sort()));
console.log("chain", ntp !== EventTarget.prototype, Object.getPrototypeOf(ntp) === EventTarget.prototype, "NodeEventTarget" in globalThis);
console.log("port is EventTarget", p1 instanceof EventTarget, typeof p1.addEventListener, Object.prototype.hasOwnProperty.call(p1, "addEventListener"));
for (const name of ["onmessage", "onmessageerror"]) {
  const d = Object.getOwnPropertyDescriptor(MessagePort.prototype, name)!;
  console.log(name, "get" in d ? "accessor" : "data", d.enumerable, d.configurable, typeof d.get, typeof d.set);
}
console.log("initial", p1.onmessage, p1.onmessageerror);
const obj = { a: 1, nested: { b: [1, 2] } };
const log: string[] = [];
p1.onmessage = function (this: unknown, e: MessageEvent) {
  log.push("recv");
  console.log("handler this===p1", this === p1, "data", JSON.stringify(e.data), "clone distinct", e.data !== obj && e.data !== null && e.data.nested !== obj.nested);
  console.log("event", Object.prototype.toString.call(e), e.constructor.name, e.target === p1, e.currentTarget === p1, JSON.stringify(e.ports), e.type);
  if (log.length === 1) p2.postMessage(null);
  else { console.log("second data", e.data); p1.close(); next(); }
};
console.log("readback", typeof p1.onmessage);
p2.postMessage(obj);
console.log("sync after post", log.length);
Promise.resolve().then(() => console.log("microtask before delivery", log.length));
try { p2.postMessage(function () {}); } catch (e) { console.log("fn post throws", (e as Error).name); }

function next() {
  const c2 = new MessageChannel();
  const f = (v: unknown) => console.log("on got", JSON.stringify(v));
  c2.port1.on("message", f);
  console.log("count after on", c2.port1.listenerCount("message"));
  c2.port1.addEventListener("message", (e: any) => console.log("ael got", e.data));
  console.log("count after ael", c2.port1.listenerCount("message"), JSON.stringify(c2.port1.eventNames()));
  c2.port1.off("message", f);
  console.log("count after off", c2.port1.listenerCount("message"));
  c2.port1.removeAllListeners("message");
  console.log("after removeAll", c2.port1.listenerCount("message"));
  c2.port1.setMaxListeners(3);
  console.log("max", c2.port1.getMaxListeners());
  c2.port1.onmessage = (e: MessageEvent) => console.log("onmessage", e.data);
  c2.port1.onmessage = null;
  console.log("after null", c2.port1.onmessage, c2.port1.listenerCount("message"), c2.port1.hasRef());
  c2.port1.close();
}
