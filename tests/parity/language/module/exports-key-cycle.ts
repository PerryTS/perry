// @ts-nocheck
var __commonJS = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);
var require_a = __commonJS(function(exports) {
  var b = require_b();
  class A { constructor() { this.v = 1; } }
  exports.A = A;
  exports.fromB = b.seen;
});
var require_b = __commonJS(function(exports) {
  var { A } = require_a();
  class B {}
  exports.B = B;
  exports.seen = typeof A;
  exports.mk = () => (A === undefined ? "partial" : new A().v);
});
var { A } = require_a();
var b = require_b();
console.log(b.seen, b.mk(), new A().v, require_a().fromB);
export default 0;
