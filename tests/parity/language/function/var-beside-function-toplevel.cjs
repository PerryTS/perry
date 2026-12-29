// `var P = function ...` beside `function P` at the top level of a CommonJS
// file: only the declaration runs at entry, the initializer runs in place.
console.log(typeof P, P());
const old = P;
var P = function () { return 3; };
function P() { return 1; }
function P() { return 2; }
console.log(typeof P, old(), P(), old === P);

var orig = wrap;
var wrap = function (x) { return orig(x) + 1; };
function wrap(x) { return x; }
console.log(wrap(1), orig(1));
