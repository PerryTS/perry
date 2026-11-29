// Shape mode is decided when EventEmitter.init runs: a `_events` object the
// program assigns afterwards is an ordinary table, so removing a listener
// deletes its key. eventNames() skips keys whose value is undefined.
import { EventEmitter } from "node:events";

const f = () => {};

class S extends EventEmitter {
  constructor() {
    super();
    (this as any)._events = {};
  }
}
const s: any = new S();
s.on("a", f);
s.on("b", f);
s.off("a", f);
console.log("subclass:", s._events, s.eventNames());

const e: any = new EventEmitter();
e._events = {};
e.on("a", f);
e.on("b", f);
e.off("a", f);
console.log("plain:", e._events, e.eventNames());

const u: any = new EventEmitter();
u.on("x", f);
u._events.y = undefined;
console.log("names skip undefined:", u.eventNames());
