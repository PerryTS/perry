// `stack`, `message` and `cause` of an Error are configurable own properties.
const e: any = new Error("m");
console.log(delete e.stack, "stack" in e, e.stack, Object.hasOwn(e, "stack"));
console.log(Object.getOwnPropertyNames(e).join(), Object.getOwnPropertyDescriptor(e, "stack"));
e.stack = "new";
console.log(e.stack, Object.getOwnPropertyNames(e).join(), Object.keys(e).join());
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(e, "stack")));

const typed: any = new TypeError("t");
console.log(Reflect.deleteProperty(typed, "stack"), typed.stack);
class Sub extends Error {}
const sub: any = new Sub("z");
console.log(delete sub["stack"], sub.stack, sub.message);

const message: any = new Error("q");
console.log(delete message.message, message.message === "", "message" in message, String(message));
message.message = "again";
console.log(Object.keys(message).join(), String(message));

const cause: any = new Error("x", { cause: 1 });
console.log(delete cause.cause, cause.cause, "cause" in cause);
try {
  (null as any).x;
} catch (caught: any) {
  delete caught.stack;
  console.log(caught.stack);
}
try {
  Buffer.alloc(-1);
} catch (internal: any) {
  console.log(Object.hasOwn(internal, "stack"), typeof internal.stack);
  console.log(delete internal.stack, internal.stack, Object.hasOwn(internal, "stack"));
}
