import * as http from "node:http";
import { Readable } from "node:stream";
// OutgoingMessage presets `_events` (close, error, finish, prefinish, drain:
// an ordinary object of Object.prototype); a listener for a preset key fills
// its slot. A once wrapper is node`s `function wrapper` with `.listener`.
const f = function myListener() {};
const g = () => {};
const res: any = new http.ServerResponse({ method: "GET" } as any);
console.log("preset", Object.keys(res._events).join(","),
  Object.getPrototypeOf(res._events) === Object.prototype, Object.hasOwn(res, "_eventsCount"));
res.on("finish", f);
res.once("close", g);
res.on("finish", g);
console.log("adds", Object.keys(res._events).join(","), res._eventsCount,
  res.listenerCount("finish"), res.listenerCount("close"), res.eventNames().join(","));
const w = res.rawListeners("close")[0];
console.log("wrapper", w.name, w.length, w.listener === g, Object.getOwnPropertyNames(w).join(","),
  Object.keys(w).join(","), JSON.stringify(Object.getOwnPropertyDescriptor(w, "listener")));
res.emit("close");
console.log("fired", res.listenerCount("close"), res._events.close, res._eventsCount);
res.off("finish", f);
res.off("finish", g);
console.log("off", Object.keys(res._events).join(","), res._eventsCount, res.eventNames().join(","));

const r: any = new Readable({ read() {} });
r.once("data", f);
r.prependOnceListener("data", g);
const [a, b] = r.rawListeners("data");
console.log("readable once", a.name, a.listener === g, b.listener === f, r.listeners("data")[0] === g);
