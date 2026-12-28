// All parts of a class are strict code, its field initializers and computed
// names too, in a script that is sloppy.
class A {
  field = function () { return typeof this; };
  static fixed = function () { return this === undefined; };
  arrow = () => (function () { return this === undefined; })();
  ["computed" + 1] = { method: function () { return typeof this; } };
  #hidden = function () { return typeof this; };
  hidden() { return this.#hidden.call(5); }
  store = function () {
    try {
      Object.freeze([1])[0] = 2;
      return "sloppy";
    } catch (e) {
      return e.name;
    }
  };
  static { this.block = function () { return typeof this; }; }
}
const a = new A();
const fixed = A.fixed;
console.log(a.field.call(5), fixed(), a.arrow(), a.computed1.method.call("s"));
console.log(A.block.call(true), a.hidden(), a.store());
const B = class { field = function () { return typeof this; }; };
console.log(new B().field.call(1));
class D extends A {
  unmapped = function (x) { arguments[0] = 9; return x; };
  [(function () { return typeof this; }).call(5)] = 1;
}
const d = new D();
console.log(d.unmapped(1), Object.keys(d).join());
function sloppy() { return typeof this; }
console.log(sloppy.call(5));
