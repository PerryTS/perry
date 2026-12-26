import { EventEmitter } from "node:events";

// What the runtime reads by itself: the text of a subclass instance's stack,
// and the value of an "error" event nobody listens to.
class E extends Error {
  get name() {
    console.log("get name");
    return "E";
  }
  toString() {
    return "S";
  }
}
console.log(typeof new E("x").stack);

const value = {
  [Symbol.for("nodejs.util.inspect.custom")]() {
    console.log("custom");
    return "shown";
  },
};
try {
  new EventEmitter().emit("error", value);
} catch (e: any) {
  console.log(e.code, e.message);
}

process.on("uncaughtException", (e: any) => {
  console.log("caught", e.code);
});
Promise.reject(
  new Proxy(
    { a: 1 },
    {
      getOwnPropertyDescriptor(t: any, k: any) {
        console.log("descriptor", String(k));
        return Reflect.getOwnPropertyDescriptor(t, k);
      },
    },
  ),
);
