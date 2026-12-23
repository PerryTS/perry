// The same rule for a class that comes from require().
const { EventEmitter: NodeEmitter } = require("node:events");
const { Readable: NodeReadable, Transform } = require("stream");

class EventEmitter { who() { return "program"; } }
class Readable { who() { return "program"; } }
class Own extends EventEmitter {}
class Queue extends NodeEmitter { constructor() { super(); this.n = 0; } }
class Source extends NodeReadable { _read() { this.push(null); } }
const q = new Queue();
q.on("a", (x) => { q.n += x; });
q.emit("a", 2);
console.log(q.n, q instanceof NodeEmitter, "who" in q, new Own().who(), new Readable().who());
console.log(new Source() instanceof NodeReadable, Object.getPrototypeOf(Source) === NodeReadable);

function nested() {
  class Transform { who() { return "nested"; } }
  return new Transform().who();
}
class Upper extends Transform { _transform(c, _e, done) { done(null, String(c).toUpperCase()); } }
console.log(nested(), new Upper() instanceof Transform);
new Upper().on("data", (c) => console.log(String(c))).end("abc");
