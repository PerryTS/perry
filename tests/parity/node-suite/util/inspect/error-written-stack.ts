// The `stack` a program wrote is what an Error prints, in brackets without frames.
import { inspect } from "node:util";

const frames = "Error: boom\n    at first (file.js:1:2)\n    at second (file.js:3:4)";
const withStack = (error: any, stack: unknown, props = {}) => {
  error.stack = stack;
  return Object.assign(error, props);
};

const plain = withStack(new Error("boom"), "custom stack");
console.log(plain);
console.log("text", plain, { plain, list: [plain] });
console.log(withStack(new Error("boom"), frames), { nested: withStack(new Error("boom"), frames) });
console.log(withStack(new Error("boom"), "custom stack", { x: 1 }));
console.log(withStack(new Error("boom"), frames, { x: 1, y: { z: 2 } }));
console.log(withStack(new TypeError("boom"), "custom stack"));
console.log(withStack(new Error("boom", { cause: 1 }), "custom stack"));
console.log(withStack(new AggregateError([1, "two"], "boom"), "custom stack"));

for (const stack of [undefined, null, "", 0, 5, true, { a: 1 }, [1, 2], "boom at once"]) {
  console.log(withStack(new Error("boom"), stack));
}
console.log(withStack(new Error("boom"), frames, { name: "Other" }));
console.log(withStack(new Error("boom"), "Other: boom", { name: "Other" }));
console.log(withStack(new Error("boom"), frames, { message: "changed" }));

const deleted = new Error("boom");
delete (deleted as any).stack;
console.log(deleted);
const define = (descriptor: PropertyDescriptor) =>
  Object.defineProperty(new Error("boom"), "stack", { configurable: true, ...descriptor });
console.log(define({ value: "defined" }), define({ get: () => "from a getter" }));
console.log(define({ get() { throw new Error("getter"); } }));
const self: any = withStack(new Error("boom"), "circular");
self.self = self;
console.log(self);

class Named extends Error {
  constructor(message: string) {
    super(message);
    this.name = "Named";
  }
}
class Plain extends Error {}
class PlainError extends Error {}
for (const make of [Named, Plain, PlainError]) {
  console.log(withStack(new make("boom"), "custom stack"));
  console.log(withStack(new make("boom"), frames));
  console.log(withStack(new make("boom"), frames, { k: 1 }));
  console.log(withStack(new make("boom"), undefined));
}
console.log(inspect(plain, { compact: false }), inspect({ a: { b: { c: plain } } }));
