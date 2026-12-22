// R-VAR-INIT in sloppy code: direct eval, with and a mapped arguments object
// can observe a var before its first assignment, or alias a parameter.
// The output must equal node's.
const show = (v) => (v === undefined ? "undefined" : String(v));

// N9: direct eval reads the var before its initializer.
function n9() { var r = eval("x"); var x = 1; return r; }
console.log("n9", show(n9()));

// N9: a with object takes the assignment.
function n9b(o) { var x; with (o) { x = 2; } return x; }
var o = { x: 5 };
console.log("n9b", show(n9b(o)), o.x);

// N11: arguments aliases the parameter a `var` redeclares.
function n11(a) { var a; arguments[0] = 9; return a; }
console.log("n11", n11(1));
function n11b() { var x = arguments.length; return x; }
console.log("n11b", n11b(), n11b(1, 2, 3));
