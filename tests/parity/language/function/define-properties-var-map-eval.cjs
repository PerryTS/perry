// A descriptor map in a `var` that a direct eval or a `with` statement
// writes before `Object.defineProperties` reads it: the accessors are those
// of the written map (ECMA-262 19.2.1.1, 9.1.1.2.5, 20.1.2.3.1).
function make() {
  function P(n) { this.n = n; }
  P.prototype.rd = function () { return this.a; };
  return P;
}
function show(name, P) {
  const o = new P(1);
  console.log(name, o.rd(), o.a, typeof o.b, "a" in o);
}
const get = (v) => ({ get: function () { return v; }, configurable: true });

var P0 = make();
var m0 = { b: get("b") };
eval("m0 = { a: get('eval') }");
Object.defineProperties(P0.prototype, m0);
show("eval", P0);

var P1 = make();
var m1 = { b: get("b") };
eval(["m1", "=", "{ a: get('built') }"].join(" "));
Object.defineProperties(P1.prototype, m1);
show("built eval", P1);

var P2 = make();
var m2 = { b: get("b") };
with ({ other: 1 }) { m2 = { a: get("with") }; }
Object.defineProperties(P2.prototype, m2);
show("with", P2);

// eval adds a key to the map
var P3 = make();
var m3 = { b: get("b") };
eval(["m3.a", "=", "get('key')"].join(" "));
Object.defineProperties(P3.prototype, m3);
show("eval key", P3);
