// CLASSREALM: the Function family born for a class value is the realm's:
// the global `Function` adopts it, whichever is reached first.
class C {
  static s(): number {
    return 1;
  }
}
console.log("first", C.s());
const keep: { i: number; s: string }[] = [];
for (let i = 0; i < 200000; i++) keep.push({ i, s: "v" + i });
console.log("kept", keep.length, keep[199999].s);
console.log("getPrototypeOf", Object.getPrototypeOf(C) === Function.prototype);
console.log("__proto__", (C as any).__proto__ === Function.prototype);
console.log("constructor", (C as any).constructor === Function);
console.log("Function.prototype.constructor", Function.prototype.constructor === Function);
console.log("Object link", Object.getPrototypeOf(Function.prototype) === Object.prototype);
console.log("fn link", Object.getPrototypeOf(function () {}) === Function.prototype);
console.log("arrow link", Object.getPrototypeOf(() => 0) === Function.prototype);
console.log("Function proto", Object.getPrototypeOf(Function) === Function.prototype);
console.log("globalThis", globalThis.Function === Function, typeof Function.prototype);
console.log("keys", Object.getOwnPropertyNames(Function.prototype).sort().join());
const d = Object.getOwnPropertyDescriptor(globalThis, "Function")!;
console.log("binding", d.writable, d.enumerable, d.configurable);
