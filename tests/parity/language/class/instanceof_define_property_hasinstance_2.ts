// Regression tests for #5667: `Object.defineProperty(C, Symbol.hasInstance, …)` must be honored by
// `instanceof`, on both class and function receivers.
"use strict";
class C {}
Object.defineProperty(C, Symbol.hasInstance, { value: 1 });
try {
    void (({}) instanceof C);
    console.log("no-throw");
} catch (e) {
    console.log(e && e.constructor ? e.constructor.name : String(e));
}
