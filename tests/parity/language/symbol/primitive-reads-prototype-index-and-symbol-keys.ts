// A Symbol reads an index key off its prototype, and a call through a symbol
// key finds the method of each primitive's prototype.
const symbol: any = Symbol("s");
(Symbol.prototype as any)["33"] = "thirty-three";
(Symbol.prototype as any)[34] = "thirty-four";
const name = "33";
console.log(symbol["33"], symbol[34], symbol["34"], symbol[33], symbol[name]);
console.log((Symbol.iterator as any)["33"], symbol.description, symbol["35"]);

const key = Symbol("key");
for (const P of [Number, String, Boolean, Symbol, BigInt] as any[]) {
  P.prototype[key] = function (this: any, a: any) {
    "use strict";
    return typeof this + a;
  };
}
const attempt = (f: () => any) => {
  try {
    console.log(f());
  } catch (e: any) {
    console.log(e.name);
  }
};
for (const value of [5, "abc", true, symbol, 5n] as any[]) {
  attempt(() => value[key](1));
  attempt(() => value?.[key]?.(2));
  attempt(() => value[key](...[3]));
  attempt(() => value[Symbol("missing")]());
}
console.log(symbol[Symbol.toPrimitive]() === symbol);
