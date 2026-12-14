// Function.prototype[@@hasInstance] is { writable: false, enumerable: false,
// configurable: false } (ECMA-262 20.2.3.6).
const d = Object.getOwnPropertyDescriptor(Function.prototype, Symbol.hasInstance)!;
console.log(d.writable, d.enumerable, d.configurable, typeof d.value);
console.log(d.value.name, d.value.length);
class A {}
console.log(d.value.call(A, new A()), d.value.call(A, {}));
// The inherited property is not writable: an assignment on a function throws
// in strict code and defines nothing.
function F() {}
try {
  (F as any)[Symbol.hasInstance] = () => true;
  console.log("assigned");
} catch (e) {
  console.log((e as Error).constructor.name);
}
console.log(Object.getOwnPropertySymbols(F).length, ({} as any) instanceof F);
// A static method or a definition still installs an own hook.
class Even {
  static [Symbol.hasInstance](n: number) { return n % 2 === 0; }
}
console.log((2 as any) instanceof Even, (3 as any) instanceof Even);
function G() {}
Object.defineProperty(G, Symbol.hasInstance, { value: () => true });
console.log(({} as any) instanceof G);
