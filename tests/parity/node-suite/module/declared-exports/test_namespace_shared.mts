// Namespaces with equal (name, attributes) lists share one
// layout descriptor. Each module must still have its own namespace object
// with its own live bindings.
import * as A from "./fixtures/ns-a.mts";
import * as B from "./fixtures/ns-b.mts";
import * as C from "./fixtures/ns-c.mts";
console.log("distinct", A !== B, A !== C);
console.log("keys", JSON.stringify(Object.keys(A)), JSON.stringify(Object.keys(B)), JSON.stringify(Object.keys(C)));
console.log("values", A.count, A.label, B.count, B.label, C.count, C.label);
A.bump(); A.bump(); B.bump();
console.log("live", A.count, B.count, C.count);
console.log("tag", A[Symbol.toStringTag], B[Symbol.toStringTag], Object.prototype.toString.call(B));
console.log("proto", Object.getPrototypeOf(A), Object.getPrototypeOf(B));
console.log("extensible", Object.isExtensible(A), Object.isExtensible(B), Object.isSealed(B), Object.isFrozen(B));
try { A.count = 5; console.log("store succeeded"); } catch (e) { console.log("store", e.constructor.name); }
try { B.extra = 1; console.log("add succeeded"); } catch (e) { console.log("add", e.constructor.name); }
console.log("after", A.count, B.count, "extra" in B);
console.log("desc", JSON.stringify(Object.getOwnPropertyDescriptor(B, "label")));
console.log("C keys own", Reflect.ownKeys(C).length, C.bump === A.bump);
