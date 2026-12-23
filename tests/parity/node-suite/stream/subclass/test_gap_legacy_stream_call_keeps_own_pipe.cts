// `Stream.call(this)` on a util.inherits subclass puts no method on the
// instance, so the subclass prototype's own `pipe` runs. The `send` package
// (Next.js and Express static files) has this shape: its own `pipe` starts the
// response, and an own copy of the base `pipe` hid it, so the request hung.
const Stream = require("node:stream");
const { inherits } = require("node:util");

function Sender(this: any, name: string) {
  Stream.call(this);
  this.name = name;
}
inherits(Sender, Stream);
Sender.prototype.pipe = function pipe(target: any) {
  this.emit("start", this.name);
  return target;
};

const make = (name: string): any => new (Sender as any)(name);
const sender = make("a");
console.log(Object.keys(sender).filter((key) => !key.startsWith("_")));
console.log(sender.pipe === Sender.prototype.pipe, sender.on === Stream.prototype.on);
console.log(sender.on("start", (name: string) => console.log("start", name)) === sender);
console.log(sender.pipe("target"));
console.log(make("b").on("error", () => {}).on("start", (n: string) => console.log("start", n)).pipe("chained"));

function Plain(this: any) {
  Stream.call(this);
}
inherits(Plain, Stream);
const source: any = new (Plain as any)();
const sink: any = new (Plain as any)();
sink.write = (chunk: string) => { console.log("write", chunk); return true; };
sink.end = () => console.log("end");
source.pipe(sink);
source.emit("data", "x");
source.emit("end");

class Modern extends Stream {
  pipe(target: any) { return `modern ${target}`; }
}
console.log((new Modern() as any).on("x", () => {}).pipe("t"));
class Inherits extends Stream {}
const inherited: any = new Inherits();
console.log(inherited.pipe === Stream.prototype.pipe, inherited.on("y", () => console.log("y")).emit("y"));
