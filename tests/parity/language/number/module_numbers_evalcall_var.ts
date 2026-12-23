// R-NUM-GLOBAL: as above, with a var.
function f() { return g + 1; }
console.log(eval("f()"));
var g = 7;
console.log(g + 1);
export {};
