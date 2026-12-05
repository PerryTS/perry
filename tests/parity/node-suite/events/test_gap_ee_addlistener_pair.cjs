// node's _addListener: the second listener turns events[type] into
// [existing, listener] (prepend: [listener, existing]) carrying
// list[kEmitting] = 0; later ones push / unshift onto that list; newListener
// runs before the listener is stored, with the once wrapper's original.
const { EventEmitter } = require("node:events");

const e = new EventEmitter();
const a = function a() {}, b = function b() {}, c = function c() {}, d = function d() {};
const order = [];
e.on("newListener", (type, fn) => {
  order.push(String(type) + ":" + (fn.name || "?") + ":" + (e.listenerCount(type)));
});
e.on("x", a);
console.log(typeof e._events.x, e._events.x === a);
e.on("x", b);
const pair = e._events.x;
console.log(Array.isArray(pair), pair.length, pair[0] === a, pair[1] === b);
console.log(Reflect.ownKeys(pair).map(String).join(","));
const sym = Object.getOwnPropertySymbols(pair)[0];
console.log(String(sym), pair[sym], Object.getOwnPropertyDescriptor(pair, sym).enumerable);
console.log(pair);
e.prependListener("x", c);
console.log(e._events.x === pair, e.listeners("x").map((f) => f.name).join(","));
e.once("x", d);
console.log(e.listeners("x").map((f) => f.name).join(","), e.rawListeners("x").length);
console.log(order.join(" "));

// prepend on a single listener makes [listener, existing].
const p = new EventEmitter();
p.on("y", a);
p.prependListener("y", b);
console.log(p.listeners("y").map((f) => f.name).join(","), Reflect.ownKeys(p._events.y).map(String).join(","));
p.prependOnceListener("y", c);
console.log(p.listeners("y").map((f) => f.name).join(","));

// rawListeners / listeners are copies without the symbol.
console.log(Reflect.ownKeys(p.rawListeners("y")).map(String).join(","));

// An events map whose key is an accessor over a real Array: read through the
// getter, the Array grows in place, the setter never runs.
const seen = [];
const arr = [a, b];
const map = { get s() { seen.push("get"); return arr; }, set s(v) { seen.push("set"); } };
const self = { _events: map, _maxListeners: 0 };
EventEmitter.prototype.on.call(self, "s", c);
for (let i = 0; i < 40; i++) EventEmitter.prototype.on.call(self, "s", d);
console.log(seen.length, seen.includes("set"), arr.length, arr[2] === c);

// An accessor over a function: the pair is stored through the setter.
const seen2 = [];
let held = a;
const map2 = { get s() { seen2.push("get"); return held; }, set s(v) { seen2.push("set"); held = v; } };
EventEmitter.prototype.on.call({ _events: map2, _maxListeners: 0 }, "s", b);
console.log(seen2.join(","), Array.isArray(held), held.length, Reflect.ownKeys(held).map(String).join(","));

// A list whose emitting count is set is copied before it grows.
const q = new EventEmitter();
q.on("z", a);
q.on("z", b);
const before = q._events.z;
const k = Object.getOwnPropertySymbols(before)[0];
before[k] = 1;
before.warned = true;
q.on("z", c);
const after = q._events.z;
console.log(after !== before, before.length, after.length, after[k], after.warned, q.listeners("z").map((f) => f.name).join(","));

// The leak check counts the list after it grew, warns once.
const w = new EventEmitter();
w.setMaxListeners(2);
process.on("warning", (warning) => console.log("warning:", warning.name, warning.count, String(warning.type)));
w.on("v", a); w.on("v", b); w.on("v", c); w.on("v", d);
console.log("warned flag:", w._events.v.warned);
setImmediate(() => console.log("done"));
