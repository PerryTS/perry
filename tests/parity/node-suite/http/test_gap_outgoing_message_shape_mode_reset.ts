// An OutgoingMessage (here a ServerResponse) presets `_events`, which puts it
// in node's shape mode: a removed listener leaves its key as `undefined`. Any
// removeAllListeners() ends shape mode, so the next time the count reaches
// zero the table resets to `{ __proto__: null }`. `_eventsCount` comes with
// the first listener, after any field set before it.
import * as http from "node:http";

const f = () => {};

const a: any = new http.ServerResponse({ method: "GET" } as any);
a.removeAllListeners("zzz");
a.on("finish", f);
a.off("finish", f);
console.log("after unknown-type removeAll:", a._events, a._eventsCount);

const b: any = new http.ServerResponse({ method: "GET" } as any);
b.on("finish", f);
b.on("q", f);
b.removeAllListeners("finish");
b.off("q", f);
console.log("after typed removeAll:", b._events, b._eventsCount);

const c: any = new http.ServerResponse({ method: "GET" } as any);
c.on("finish", f);
c.on("q", f);
c.off("q", f);
console.log("shape mode keeps keys:", Object.keys(c._events).join(","), c.eventNames());

const d: any = new http.ServerResponse({ method: "GET" } as any);
d.statusCode = 201;
d.on("finish", f);
console.log("count after a field:", Object.keys(d).slice(-3).join(","));

// `this._events ??= { ... }`: a receiver's own table survives the constructor.
const recv: any = Object.create(http.ServerResponse.prototype);
let heard = 0;
recv._events = { finish: () => heard++ };
(http.ServerResponse as any).call(recv, { method: "GET" });
recv.emit("finish");
console.log("existing table kept:", heard, Object.keys(recv._events).join(","));
