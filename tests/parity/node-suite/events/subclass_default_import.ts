// `import EventEmitter from "node:events"` binds node's `module.exports`, the
// EventEmitter constructor itself: a subclass of it inherits the constructor
// and its prototype in every class form. No named import stands here: reading
// one installs the module before the first subclass.
import EventEmitter from "node:events";
import Aliased from "events";

class Queue extends EventEmitter {}
const q: any = new Queue();
q.on("a", (x: number) => console.log("got", x));
console.log(q.emit("a", 1), q.emit("b"), q.listenerCount("a"));
console.log(q instanceof EventEmitter, q instanceof Queue, Aliased === EventEmitter);
console.log(Object.getPrototypeOf(Queue) === EventEmitter, Object.getPrototypeOf(Queue.prototype) === EventEmitter.prototype);
console.log((Queue as any).defaultMaxListeners, typeof (Queue as any).once, new Queue().getMaxListeners());

class Job extends Queue {
  done = 0;
  name: string;
  constructor(name: string) {
    super();
    this.name = name;
    this.on("done", () => { this.done++; });
  }
}
const j = new Job("x");
j.emit("done");
j.emit("done");
console.log(j.name, j.done, j instanceof EventEmitter);

const Expression = class extends EventEmitter {
  constructor() { super({ captureRejections: true }); }
};
const e: any = new Expression();
e.once("a", () => console.log("once"));
console.log(e.emit("a"), e.emit("a"));

function make() {
  class Local extends EventEmitter { hello() { return this.eventNames().length; } }
  return new Local();
}
console.log(make().hello(), make() instanceof EventEmitter);

class FromAlias extends Aliased {}
console.log(new FromAlias() instanceof EventEmitter);
