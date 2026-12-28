// Redefining a non-writable property with the value it already has succeeds
// (ECMA-262 10.1.6.3): a frozen Error accepts its own message, stack, cause
// and errors, and refuses any other value.
const attempt = (name: string, f: () => any) => {
  try {
    console.log(name, String(f()));
  } catch (e: any) {
    console.log(name, e.name);
  }
};
const frozen: any = Object.freeze(new Error("the message", { cause: { a: 1 } }));
const aggregate: any = Object.freeze(new AggregateError([1, 2], "many"));
for (const [error, key] of [[frozen, "message"], [frozen, "stack"], [frozen, "cause"], [aggregate, "errors"]]) {
  // V8 keeps `stack` as an accessor, which takes no value.
  if (key !== "stack") attempt(key + " same", () => Reflect.defineProperty(error, key, { value: error[key] }));
  attempt(key + " own descriptor", () =>
    Object.defineProperty(error, key, Object.getOwnPropertyDescriptor(error, key)!) === error);
  attempt(key + " other", () => Reflect.defineProperty(error, key, { value: "other" }));
  attempt(key + " other, defineProperty", () => Object.defineProperty(error, key, { value: "other" }));
  attempt(key + " writable", () => Reflect.defineProperty(error, key, { writable: true }));
}
attempt("text", () => Reflect.defineProperty(frozen, "message", { value: ["the", "message"].join(" ") }));
console.log(frozen.message, frozen.cause.a, aggregate.errors.join(), Object.keys(frozen).length);

const sealed: any = Object.seal(new Error("before"));
attempt("sealed", () => Reflect.defineProperty(sealed, "message", { value: "after" }));
console.log(sealed.message, Object.keys(sealed).length);
