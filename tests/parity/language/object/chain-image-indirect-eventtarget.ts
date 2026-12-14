// CHAINIMG: a declared-layout family born indirectly. Listing a builtin
// prototype's own symbols touches the realm core, which attaches the
// perf_hooks constructor; that constructor's prototype extends this family's
// prototype, so the runtime births the family although the program never names
// it (nor anything that makes its realm reach it). Its layout is not defined in
// the program, so it takes the generic birth (before the fix: an abort).
const syms = Object.getOwnPropertySymbols(Array.prototype);
console.log(syms.includes(Symbol.iterator), typeof (Function.prototype as any)[Symbol.hasInstance]);
const a: any = [3, 1, 2];
console.log(Object.getPrototypeOf(a) === Array.prototype, [...a].sort().join(","));
class Box { v = 1; }
console.log(Object.getOwnPropertyNames(Object.getPrototypeOf(new Box())).join(","), Object.keys(new Box()).join(","));
