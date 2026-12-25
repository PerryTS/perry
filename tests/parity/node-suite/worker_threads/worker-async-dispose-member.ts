// Worker.prototype holds a Symbol.asyncDispose method: a branch on it runs.
import { Worker } from "node:worker_threads";

class Box {
  v: any = 1;
  get() {
    return this.v;
  }
}

const literal = new Box();
const dispose: any = (Worker.prototype as any)[Symbol.asyncDispose];
if (typeof dispose === "function") literal.v = "text";
console.log(literal.get() + 1, typeof dispose);

const tested = new Box();
if (Symbol.asyncDispose in Worker.prototype) tested.v = "text";
console.log(tested.get() + 1);

const described = new Box();
const descriptor: any = Object.getOwnPropertyDescriptor(
  Worker.prototype,
  Symbol.asyncDispose,
);
if (descriptor) described.v = "text";
console.log(described.get() + 1, descriptor.writable, descriptor.enumerable);
