// Regression tests for #5667: `Object.defineProperty(C, Symbol.hasInstance, …)` must be honored by
// `instanceof`, on both class and function receivers.
"use strict";
// Hook returning false wins over the ordinary class-chain fast path.
class C1 {}
Object.defineProperty(C1, Symbol.hasInstance, { value() { return false; } });
console.log("1:" + (new C1() instanceof C1));

// Brand-style hook (zod 4 installs its instanceof check exactly this way).
class D {}
Object.defineProperty(D, Symbol.hasInstance, { value: (x) => !!(x && x.__d) });
console.log("2a:" + (({ __d: 1 }) instanceof D));
console.log("2b:" + (({}) instanceof D));

// Explicit `value: undefined` is "no hook" → ordinary instanceof (no throw).
class C3 {}
Object.defineProperty(C3, Symbol.hasInstance, { value: undefined });
console.log("3:" + (new C3() instanceof C3));

// Function receiver, plus a generic redefine that must NOT clobber the hook.
function F() {}
Object.defineProperty(F, Symbol.hasInstance, { value: (x) => x === 42, configurable: true });
console.log("5a:" + ((42) instanceof F));
Object.defineProperty(F, Symbol.hasInstance, { enumerable: true });
console.log("5b:" + ((42) instanceof F));

// Plain inheritance still works (no own hook present).
class A {}
class B extends A {}
console.log("6a:" + (new B() instanceof A));
console.log("6b:" + (new A() instanceof B));
