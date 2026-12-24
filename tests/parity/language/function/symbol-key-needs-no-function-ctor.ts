// A symbol key on globalThis or on a function is never "Function" or
// "constructor", and `Function.call.bind(..)` only reads
// Function.prototype.call: none of these reaches the Function constructor,
// so the program links no interpreter and still runs.
const kOrigin = Symbol("parity.symbol-key.origin");
const kLocal = Symbol("parity.symbol-key.local");

(globalThis as any)[kOrigin] = "origin";
console.log((globalThis as any)[kOrigin]);

class Handler {
  static [kLocal](n: number): number {
    return n * 2;
  }
}
console.log((Handler as any)[kLocal](21));

const hasInstance = Function.call.bind(Function.prototype[Symbol.hasInstance]);
console.log(hasInstance(Handler, new Handler()), hasInstance(Handler, {}));

function plain() {}
console.log(typeof (plain as any)[Symbol.iterator]);
