// A sloppy direct eval of a text known only at run time writes the function and
// class declarations it sees; a `var` or function it declares in a function
// leaves the module binding of that name alone.
function t() {}
class Direct {}
const n = String(process.argv.length * 3);
let l = 1; const c = 2; class K {}
var v = 5;
function f() {}
function g() { return 1; }
const fs = require("fs");
function tr(s) { try { return eval(s); } catch (e) { return e.name + ": " + e.message; } }
function show(name, s) { console.log(name, tr(s)); }
show("let", "l = " + n + "; l * 3"); console.log(l);
show("var-let", "var l = " + n + "; l * 3"); console.log(l);
show("const", "c = " + n + "; c * 3"); console.log(c);
show("var-const", "var c = " + n + "; c * 3"); console.log(c);
show("class", "K = " + n + "; K * 3"); console.log(typeof K);
show("var-class", "var K = " + n + "; K * 3"); console.log(typeof K);
show("fn assign", "f = " + n + "; f * 3"); console.log(typeof f);
show("var-fn", "var g = " + n + "; g * 3"); console.log(typeof g);
show("var-v", "var v = " + n + "; v * 3"); console.log(v);
show("fn-decl", "function v(){ return " + n + "}; typeof v"); console.log(v);
show("import", "fs = " + n); console.log(typeof fs);
console.log(eval("var t = " + n + "; t * 3"), typeof t);
console.log(eval("Direct = " + n + "; Direct * 3"), typeof Direct);
console.log(eval("f = " + n + "; f*3"), typeof f);
function h() { return 7; }
console.log(eval("function h(){ return " + n + " } h()"), h());
function outer() {
  function inner() { return 1; }
  const r = eval("var inner = " + n + "; inner * 3");
  return [r, typeof inner];
}
console.log(outer());
function outer2() {
  function inner() { return 1; }
  const r = (() => eval("inner = " + n + "; inner * 3"))();
  return [r, typeof inner];
}
console.log(outer2());
function outer3(p) { const r = eval("var p = " + n + "; p * 3"); return [r, p]; }
console.log(outer3(1));
function outer5() { { function b() {} const r = eval("typeof b" + (n ? "" : "x")); return r; } }
console.log(outer5());
try { eval("let g = " + n + "; g"); console.log(typeof g); } catch (e) { console.log(e.message); }
function nested() {
  class Inner {}
  const r = eval("Inner = " + n + "; Inner * 3");
  return [r, typeof Inner];
}
console.log(nested());
