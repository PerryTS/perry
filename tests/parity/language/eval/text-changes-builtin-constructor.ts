// Code run from text the compiler cannot see does not change the `constructor`
// of a built-in prototype, nor what the prototype inherits from: the write
// throws a TypeError (Node lets it through). Reads, calls and the text's own
// prototypes work as in Node.
import * as vm from "node:vm";

const run = (body: string): string => {
  try {
    return String(new Function("X", process.argv[2] || body)(function X() {}) ?? "ok");
  } catch (e) {
    return (e as Error).name + ": " + (e as Error).message;
  }
};

console.log(run("Map.prototype.constructor = X"));
console.log(new Map().constructor === Map);
console.log(run("Array.prototype['con' + 'structor'] = X"));
console.log([1].constructor === Array);
console.log(run("Object.defineProperty(Date.prototype, 'constructor', { value: X })"));
console.log(run("Object.defineProperty(URL.prototype, 'constructor', { get: function () { return X; } })"));
console.log(run("Object.defineProperties(Uint8Array.prototype, { constructor: { value: X } })"));
console.log(run("return Reflect.defineProperty(Set.prototype, 'constructor', { value: X })"));
console.log(run("RangeError.prototype.__defineGetter__('constructor', function () { return X; })"));
console.log(run("RegExp.prototype.__defineSetter__('constructor', function () {})"));
console.log(run("delete Promise.prototype.constructor"));
console.log(run("Object.assign.call(Object, String.prototype, { constructor: X })"));
console.log(run("Math.constructor = X"));
console.log(run("Object.setPrototypeOf(Uint8Array.prototype, { marker: 1 })"));
console.log(run("RangeError.prototype.__proto__ = { marker: 1 }"));
console.log((new Uint8Array(1) as any).marker, (new RangeError("r") as any).marker, new RangeError("r") instanceof Error);

console.log(run("return new Map.prototype.constructor([[1, 2]]).size + [].constructor.of(7)[0]"));
console.log(run("function A() {} A.prototype = Object.create(Array.prototype); A.prototype.constructor = A; return new A().constructor === A"));
console.log(run("var a = [1]; a.constructor = X; return a.constructor === X"));
// A context has built-ins of its own.
console.log(vm.runInNewContext(process.argv[3] || "Map.prototype.constructor = 1; Map.prototype.constructor = 2; Map.prototype.constructor"));
// Compiled code still changes it.
(WeakMap.prototype as any).constructor = Map;
console.log(new WeakMap().constructor === Map);
