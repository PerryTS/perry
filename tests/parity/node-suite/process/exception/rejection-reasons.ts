// A rejection reason that is no error reaches the 'uncaughtException' listeners
// in an ERR_UNHANDLED_REJECTION that names it; an error arrives as it is (#18079).
class AppError extends Error { detail = 1; }
class Point { x = 1; }
class Named { toString() { return "never called"; } }
class Inherits extends Named {}
class Restores extends Named {}
Restores.prototype.toString = Object.prototype.toString;
const reasons: [string, any][] = [
  ["number", 5], ["string", "text"], ["empty", ""], ["undefined", undefined], ["null", null],
  ["bigint", 7n], ["boolean", false], ["symbol", Symbol("s")], ["object", { a: 1 }],
  ["array", [1, 2]], ["class", new Point()], ["function", function named() { return 1; }],
  ["function with a stack", Object.assign(() => 1, { stack: "x" })], ["date", new Date(0)],
  ["regexp", /a/g], ["map", new Map()], ["own toString", { toString() { throw 1; } }],
  ["typed array", new Uint8Array([1, 2])], ["float array", new Float64Array(1)], ["buffer", Buffer.from("ab")],
  ["array buffer", new ArrayBuffer(2)], ["data view", new DataView(new ArrayBuffer(1))],
  ["class toString", new Named()], ["inherited toString", new Inherits()],
  ["restored toString", new Restores()], ["own restored toString", { toString: Object.prototype.toString }],
  ["name and message", { name: "N", message: "M" }],
  ["own stack", { stack: "s" }], ["error", new Error("e")], ["type error", new TypeError("t")],
  ["subclass", new AppError("sub")], ["aggregate", new AggregateError([], "a")],
];
let i = 0;
process.on("uncaughtException", (e: any, origin) => {
  const [name, reason] = reasons[i++];
  console.log(name, e === reason, e instanceof Error, origin);
  if (e !== reason) {
    console.log(" ", e.name, e.code, Object.keys(e).sort().join());
    console.log(" ", e.message);
    console.log(" ", String(e.stack).split("\n")[0].slice(0, 40));
  }
  if (i < reasons.length) Promise.reject(reasons[i][1]);
});
Promise.reject(reasons[0][1]);
