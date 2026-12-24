// node's _addListener treats any defined, non-function events[type] as a
// list: it reads list[kEmitting], calls the list's own push / unshift, then
// runs the leak check with the list's length and warned flag.
const { EventEmitter } = require("node:events");

const log = [];
const a = () => {}, b = () => {}, c = () => {};
const list = {
  items: [a],
  get length() { log.push("length"); return this.items.length; },
  push(cb) { log.push("push"); this.items.push(cb); },
  unshift(cb) { log.push("unshift"); this.items.unshift(cb); },
  get warned() { log.push("warned"); return false; },
  set warned(v) { log.push("set warned " + v); },
};
const e = new EventEmitter();
e.setMaxListeners(1);
e._events.x = list;
e.on("x", b);
console.log(log.join(","), list.items.length, list.items[1] === b, e._events.x === list);
log.length = 0;
e.prependListener("x", c);
console.log(log.join(","), list.items[0] === c);

// No limit: neither length nor warned is read.
log.length = 0;
const f = new EventEmitter();
f.setMaxListeners(0);
f._events.y = list;
f.on("y", a);
console.log("unlimited:", log.join(","));

// A list without push throws node's TypeError; nothing is stored.
const g = new EventEmitter();
g._events.z = { length: 1 };
try {
  g.on("z", a);
  console.log("no throw");
} catch (err) {
  console.log(err instanceof TypeError, err.constructor.name);
}
console.log(typeof g._events.z, g._events.z.length);

// A number is a list too: Number.prototype has no push.
const h = new EventEmitter();
h._events.n = 5;
try { h.on("n", a); console.log("no throw"); } catch (err) { console.log("number list:", err instanceof TypeError); }
console.log(h._events.n);

process.on("warning", (w) => console.log("warning:", w.name, w.count, w.type));
setImmediate(() => console.log("done"));
