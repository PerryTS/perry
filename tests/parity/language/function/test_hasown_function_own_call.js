function check(obj, key) { return Object.prototype.hasOwnProperty.call(obj, key); }
const method = Object.prototype.hasOwnProperty;
const receiver = { mine: true };
method.call = function(obj, k) { return obj.mine && k === "absent"; };
console.log(check(receiver, "absent"));
delete method.call;
console.log(check(receiver, "absent"));

// A computed key makes argument evaluation observable after the method read.
let reads = 0;
function key() { reads++; return "x"; }
function invoke(fn, obj) { return fn.call(obj, key()); }
function custom(k) { return this[k]; }
const obj = {x: 41};
console.log(invoke(custom, obj));
custom.call = function(obj, k) { return obj[k] + 1; };
console.log(invoke(custom, obj));
delete custom.call;
console.log(invoke(custom, obj));
console.log(reads);
