import { Duplex, PassThrough, Readable, Transform, Writable } from "node:stream";
// A stream constructor presets `_events` (node's `this._events ??= {...}`):
// an ordinary object of Object.prototype whose common event keys hold
// undefined; `_eventsCount` stays inherited until the first listener.
const f = () => {};
const g = () => {};
const streams: [string, any][] = [
  ["Readable", new Readable({ read() {} })],
  ["Writable", new Writable({ write(_c: any, _e: any, cb: any) { cb(); } })],
  ["Duplex", new Duplex({ read() {}, write(_c: any, _e: any, cb: any) { cb(); } })],
  ["Transform", new Transform()],
  ["PassThrough", new PassThrough()],
];
for (const [name, s] of streams) {
  console.log(name, Object.keys(s._events).join(","),
    Object.getPrototypeOf(s._events) === Object.prototype,
    Object.hasOwn(s, "_eventsCount"), s._eventsCount, s.eventNames().join(","));
}

const r: any = new Readable({ read() {} });
r.on("end", f);
console.log("on", Object.keys(r._events).join(","), Object.hasOwn(r, "_eventsCount"), r._eventsCount,
  r.eventNames().join(","), r.listenerCount("end"), r.listenerCount("close"), "end" in r._events);
r.on("end", g);
r.prependListener("end", g);
console.log("more", r.listenerCount("end"), r.listeners("end")[0] === g, r._eventsCount);
r.off("end", g);
r.off("end", g);
r.off("end", f);
console.log("off", Object.keys(r._events).join(","), r._eventsCount, r._events.end, r.eventNames().join(","));
r.on("foo", f);
r.once("end", f);
console.log("foo", Object.keys(r._events).join(","), r._eventsCount, r.eventNames().join(","));
r.emit("end");
console.log("emitted", r._events.end, r._eventsCount, r.listenerCount("end"));
r.on("end", f);
r.on("end", g);
r.removeAllListeners("end");
console.log("removeAll(end)", Object.keys(r._events).join(","), r._eventsCount);
r.removeAllListeners();
console.log("removeAll()", Object.keys(r._events).join(","), r._eventsCount, Object.getPrototypeOf(r._events));

const w: any = new Writable({ write(_c: any, _e: any, cb: any) { cb(); } });
const seen: string[] = [];
w.on("newListener", (name: string) => seen.push(String(name)));
w.once("finish", f);
w.on("drain", f);
console.log("newListener", seen.join(","), Object.keys(w._events).join(","), w._eventsCount);
w.emit("finish");
console.log("once fired", w._events.finish, w._eventsCount, w.listenerCount("finish"));

const d: any = new Duplex({ read() {}, write(_c: any, _e: any, cb: any) { cb(); } });
d.setMaxListeners(20);
for (let i = 0; i < 12; i++) d.on("data", f);
console.log("many", d.listenerCount("data"), d._eventsCount, Object.keys(d._events).join(","));
