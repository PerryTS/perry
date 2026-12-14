// @ts-nocheck
// Object.prototype.hasOwnProperty.call through a shadowed Object binding or a user hasOwnProperty
// is not the realm has-own check.
const o = { a: 1 };
function viaLocal(Object) { return Object.prototype.hasOwnProperty.call(o, "a"); }
console.log(viaLocal({ prototype: { hasOwnProperty: { call: (t, k) => "fake:" + k } } }));
console.log(viaLocal(globalThis.Object));
const P = { hasOwnProperty: function (k) { return "mine:" + k + ":" + this.a; } };
console.log(P.hasOwnProperty.call(o, "a"));
