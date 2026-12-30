// Sloppy code: `arguments[0]` and the parameter are one binding.
function f(p) { arguments[0] = "w"; return "x" + p; }
function g(p) { p = "w"; return "x" + p + arguments[0]; }
function h(p, q) { if (q) arguments[0] = q; return "x" + p; }
function d(p = "d") { arguments[0] = "w"; return "x" + p; }
function put(a) { a[0] = "z"; }
function k(p) { put(arguments); return "x" + p; }
console.log(f("a"), f("b"), f(), g("a"), g(), h("a"), h("a", "c"), h("b", "e"), d("a"), d(), d(undefined), k("a"), k("b"), k());
