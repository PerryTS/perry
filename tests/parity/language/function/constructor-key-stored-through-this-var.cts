// The `constructor` an old-style constructor function stores on each instance,
// through `var x = this` and after an `instanceof` guard, or fails to store.
let seen;
function H(v) { var x = this; if (!(x instanceof K)) x.w = 1; x.constructor = H; x.v = v; }
class K { static [Symbol.hasInstance](o) { seen = o.constructor; return false; } }
console.log(new H(1).constructor === H, seen === Object, seen.name);
function G(v) { var x = this; x.constructor = G; x.v = v; }
const g = new G(2); console.log(g.constructor === G, new g.constructor(3).v);
delete g.constructor; console.log(g.constructor === G, g.constructor.name);
function F(v) { var x = this; if (v) return new F(0); x.constructor = Array; }
console.log(new F(1).constructor === Array, new (new F(1).constructor)(3).length);
function Z(v) { "use strict"; var x = this; try { x.constructor = 1; } catch (e) { console.log(e.name); } }
Object.freeze(Object.prototype); const z = new Z(); console.log(typeof z.constructor);
