// A computed key that is not a symbol may spell "constructor": a function's
// constructor is Function, so the program needs the interpreter, also when a
// symbol key elsewhere in the module needs none.
const kSym = Symbol("parity.computed-key.symbol");
console.log(typeof (globalThis as any)[kSym]);

const key = ["con", "structor"].join("");
const F = (function () {} as any)[key];
console.log(F("a", "b", "return a + b")(2, 3));
