// CHAINIMG: Symbol-keyed builtin prototype members (well-known symbol keys
// on the declared layouts: Array.prototype[@@iterator], Function.prototype
// [@@hasInstance], @@toStringTag and @@iterator on the other families).
const a: any = [1, 2, 3];
console.log(typeof a[Symbol.iterator], Array.prototype[Symbol.iterator] === Array.prototype.values);
console.log(Symbol.iterator in a, Object.getOwnPropertySymbols(Array.prototype).length);
console.log(typeof (Function.prototype as any)[Symbol.hasInstance]);
console.log((Function.prototype as any)[Symbol.hasInstance].call(Array, a), a instanceof Array);
console.log(Symbol.hasInstance in (() => 0), Object.prototype.hasOwnProperty.call(Function.prototype, Symbol.hasInstance));
const d = Object.getOwnPropertyDescriptor(Function.prototype, Symbol.hasInstance)!;
console.log(d.writable, d.enumerable, d.configurable);
const di = Object.getOwnPropertyDescriptor(Array.prototype, Symbol.iterator)!;
console.log(di.writable, di.enumerable, di.configurable);
console.log(Object.prototype.toString.call(a), Object.prototype.toString.call(new Map()));
console.log(Object.prototype.toString.call(new Set()), Object.prototype.toString.call(Promise.resolve()));
console.log((Map.prototype as any)[Symbol.toStringTag], (Set.prototype as any)[Symbol.iterator] === Set.prototype.values);
console.log((Map.prototype as any)[Symbol.iterator] === Map.prototype.entries, typeof (RegExp.prototype as any)[Symbol.match]);
console.log(typeof (Symbol.prototype as any)[Symbol.toPrimitive], (Symbol.prototype as any)[Symbol.toStringTag]);
const tad = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag)!;
console.log(typeof tad.get, tad.enumerable, (new Uint8Array(1) as any)[Symbol.toStringTag]);
console.log(Object.getOwnPropertySymbols(Map.prototype).length, Object.getOwnPropertySymbols(RegExp.prototype).length);

// A program symbol on builtin prototypes that admit adds.
const mine = Symbol("mine");
(Array.prototype as any)[mine] = "on-array";
(Map.prototype as any)[mine] = "on-map";
console.log(a[mine], (new Map() as any)[mine], ({} as any)[mine], mine in a);
console.log(Object.getOwnPropertySymbols(Array.prototype).length);
delete (Array.prototype as any)[mine];
delete (Map.prototype as any)[mine];
console.log(a[mine], mine in a, (new Map() as any)[mine]);

// A class's own @@hasInstance and @@iterator.
class Even {
  static [Symbol.hasInstance](n: number) { return n % 2 === 0; }
}
console.log((2 as any) instanceof Even, (3 as any) instanceof Even);
class Bag {
  *[Symbol.iterator]() { yield 1; yield 2; }
}
console.log([...new Bag()].join(","), [...a].length);
