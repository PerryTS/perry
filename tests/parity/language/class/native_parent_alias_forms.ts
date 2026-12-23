// The class with the native name is imported, a class expression, a nested
// class, or the subclass itself.
import Emitter, { EventEmitter as NodeEmitter } from "node:events";
import { AsyncResource as NodeResource } from "node:async_hooks";
import { Duplex as NodeDuplex, PassThrough, Readable as NodeReadable, Writable as NodeWritable } from "node:stream";
import { AsyncResource, Duplex as ProgramDuplex } from "./fixtures/native_named_classes.ts";

class OwnResource extends AsyncResource {}
class Resource extends NodeResource { constructor() { super("resource"); } }
console.log(new OwnResource().who(), new Resource() instanceof NodeResource, typeof new Resource().asyncId());

class OwnDuplex extends ProgramDuplex {}
class Both extends NodeDuplex { _read() {} _write(c: any, _e: any, done: () => void) { console.log("duplex", String(c)); done(); } }
console.log(new OwnDuplex().who(), new Both() instanceof NodeDuplex);
new Both().end("a");

const Writable = class { who() { return "expression"; } };
class OwnWritable extends Writable {}
class Sink extends NodeWritable { _write(c: any, _e: any, done: () => void) { console.log("sink", String(c)); done(); } }
console.log(new OwnWritable().who(), new Sink() instanceof NodeWritable);
new Sink().end("b");

class Readable extends NodeReadable {
  sent = false;
  _read() { this.push(this.sent ? null : "c"); this.sent = true; }
}
class More extends Readable {}
new More().on("data", (c) => console.log("readable", String(c))).on("end", () => console.log("end"));
console.log(new More() instanceof NodeReadable, Object.getPrototypeOf(Readable) === NodeReadable);

function nested() {
  class PassThrough { who() { return "nested"; } }
  class Own extends PassThrough {}
  return new Own().who();
}
class Pass extends PassThrough {}
console.log(nested(), new Pass() instanceof PassThrough, Object.getPrototypeOf(Pass) === PassThrough);
new Pass().on("data", (c) => console.log("pass", String(c))).end("d");

class EventEmitter { who() { return "program"; } }
class OwnEmitter extends EventEmitter {}
for (const C of [class A extends Emitter {}, class B extends NodeEmitter { constructor() { super({ captureRejections: true }); } }]) {
  const e = new C();
  e.once("x", (v: number) => console.log("got", v));
  console.log(new OwnEmitter().who(), e.emit("x", 5), e.emit("x", 6), "who" in e, e instanceof NodeEmitter);
}
