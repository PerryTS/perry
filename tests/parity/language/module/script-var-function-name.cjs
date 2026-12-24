// A `var` without an initializer keeps the function of the same name.
console.log(typeof same, same());
function same() { return "function"; }
var same;
console.log(typeof same, same());
{ var same; }
console.log(typeof same, same());
var same = 1;
console.log(typeof same);
