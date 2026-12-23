// The same from a CommonJS entry whose require() throws.
process.on("uncaughtException", (e: any) => console.log("listener", e.message));
process.on("exit", (code) => console.log("exit", code));
setTimeout(() => console.log("timer"), 1);
process.nextTick(() => console.log("tick"));
Promise.resolve().then(() => console.log("microtask"));
try {
  require("./fixtures/uncaught_dependency.cjs");
} catch (e: any) {
  console.log("caught", e.message);
}
require("./fixtures/uncaught_other.cjs");
console.log("never");
