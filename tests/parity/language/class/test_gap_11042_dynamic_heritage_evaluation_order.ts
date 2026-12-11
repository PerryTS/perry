// #11042: each evaluation of a dynamic-heritage class expression is its own
// class. The EventEmitter-derived evaluation must keep its ancestry whichever
// evaluation comes first, so `.on` stays EventEmitter.prototype.on and is
// never routed to the `events` module's static `on(emitter, name)`.
import { EventEmitter } from "node:events";

function attach(BaseClass: any, commands: Record<string, string>) {
  const RESP = 2,
    Class = class extends BaseClass {};
  for (const [name, cmd] of Object.entries(commands)) {
    Class.prototype[name] = function (this: any) {
      return `${cmd}/${RESP}`;
    };
  }
  return Class;
}

class Plain {
  constructor() {
    console.log("Plain constructor");
  }
}
class Emitter extends EventEmitter {
  tag: string;
  constructor(tag: string) {
    super();
    this.tag = tag;
  }
}

// Plain first, emitter second, then a third evaluation after construction.
const P = attach(Plain, { exec: "EXEC" });
const E = attach(Emitter, { get: "GET" });
const viaCreate = Object.create(new E("e1"));
const direct = new E("e2");
const Q = attach(Plain, { ping: "PING" });

for (const c of [viaCreate, direct]) {
  console.log(c.tag, c instanceof EventEmitter, c instanceof E, c.on === EventEmitter.prototype.on);
  c.on("error", (err: string) => console.log(c.tag, "caught", err));
  console.log(c.tag, "emit", c.emit("error", "boom"), "count", c.listenerCount("error"));
  console.log(c.tag, "get", c.get(), "exec", typeof c.exec, "ping", typeof c.ping);
}
const p = new P();
const q = new Q();
console.log("P!==E", P !== E, "P!==Q", P !== Q);
console.log("p.exec", p.exec(), "p.on", typeof p.on, "p.ping", typeof p.ping);
console.log("q.ping", q.ping(), "q.exec", typeof q.exec, "q instanceof Plain", q instanceof Plain);
