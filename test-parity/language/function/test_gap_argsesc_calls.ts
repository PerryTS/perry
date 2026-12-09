// ARGSESC witness (R-ARGS-WORD): an arguments object's raw header word equal to its
// kind's birth word is the whole proof of its exact birth layout; every change below
// leaves that word, and every read must still see the changed object.
function sum() { let t = 0; for (let i = 0; i < arguments.length; i++) t += arguments[i]; return t; }
function viaApply(a, b, c) { return sum.apply(null, arguments); }
function viaSpread(a, b, c) { return sum(...arguments); }
function viaSlice(a, b, c) { return Array.prototype.slice.call(arguments).join(","); }
function viaIter(a, b, c) { return [...arguments].join(","); }
function viaFrom(a, b, c) { return Array.from(arguments).join(","); }
function lenShort(a, b, c) { arguments.length = 2; return [sum.apply(null, arguments), [...arguments].join(",")].join("/"); }
function lenLong(a, b, c) { arguments.length = 5; return [sum.apply(null, arguments), Array.from(arguments).join(",")].join("/"); }
function added(a, b, c) { arguments.k = 1; return [sum.apply(null, arguments), sum(...arguments)].join("/"); }
function holed(a, b, c) { delete arguments[1]; return [sum.apply(null, arguments), Array.from(arguments).join(",")].join("/"); }
function getter(a, b, c) { Object.defineProperty(arguments, "0", { get() { return 100; } }); return [sum.apply(null, arguments), sum(...arguments)].join("/"); }
function lenGetter(a, b, c) { Object.defineProperty(arguments, "length", { get() { return 1; } }); return [sum.apply(null, arguments), [...arguments].join(",")].join("/"); }
function strictS(a, b, c) { "use strict"; a = 50; return [sum.apply(null, arguments), sum(...arguments)].join("/"); }
function mappedS(a, b, c) { a = 50; return [sum.apply(null, arguments), sum(...arguments)].join("/"); }
function pass(o) { return o.length * 1000 + o[0] + o[o.length - 1]; }
function escNested(a, b, c) { return pass(arguments) + (function () { return pass(arguments); })(7, 8); }
for (const f of [viaApply, viaSpread, viaSlice, viaIter, viaFrom, lenShort, lenLong, added, holed, getter, lenGetter, strictS, mappedS, escNested]) {
  console.log(f.name, f(1, 2, 3));
}
let t = 0;
for (let i = 0; i < 2000; i++) t = (t + pass((function (x, y) { if (i % 3 === 0) arguments.length = 1; return arguments; })(i, 2))) % 1000003;
console.log("t", t);
