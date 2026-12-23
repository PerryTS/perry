// `require("events")` is the EventEmitter constructor itself.
const EventEmitter = require("events");

class Queue extends EventEmitter {
  constructor() { super(); this.n = 0; }
}
const q = new Queue();
q.on("a", (x) => { q.n += x; });
q.emit("a", 2);
console.log(q.n, q instanceof EventEmitter, q instanceof EventEmitter.EventEmitter, Queue.defaultMaxListeners);

const Expression = class extends EventEmitter {};
const e = new Expression();
e.once("a", () => console.log("once"));
console.log(e.emit("a"), e.emit("a"));
module.exports = Queue;
