"use strict";
// Object.freeze(Object.prototype) in strict code: a store onto it throws a
// TypeError, and so does a [[Set]] of a key it owns (toString) on an object
// that inherits it, also in a class constructor; a new key is still added.
function t(name, f) {
  try { console.log(name, f()); } catch (e) { console.log(name, "throws", e.constructor.name); }
}
const o = {};
Object.freeze(Object.prototype);
t("toString", () => { o.toString = function () { return "mine"; }; return String(o); });
console.log("own toString", Object.prototype.hasOwnProperty.call(o, "toString"));
t("fresh", () => { o.fresh = 1; return o.fresh; });
t("added", () => { Object.prototype.added = 2; return o.added; });
t("proto toString", () => { Object.prototype.toString = function () { return "r"; }; return String({}); });
class C { constructor() { this.toString = function () { return "C"; }; this.b = 2; } }
t("class ctor", () => String(new C()));
class D { constructor() { try { this.toString = function () { return "D"; }; } catch (e) { this.caught = e.constructor.name; } this.b = 3; } }
const d = new D();
console.log("caught in ctor", d.caught, Object.prototype.hasOwnProperty.call(d, "toString"), d.b, String(d));
