function lookup(holder, obj, key) { return holder.hasOwnProperty.call(obj, key); }
const holder = {a: 1, b: 2, c: 3, hasOwnProperty: Object.prototype.hasOwnProperty};
const item = {x: 1};
console.log(lookup(holder, item, "missing"));
holder.hasOwnProperty = function(key) { return this.x + ":" + key; };
console.log(lookup(holder, item, "missing"));

// A computed key makes argument evaluation observable after the method read.
let reads = 0;
function key() { reads++; return "x"; }
function invoke(fn, obj) { return fn.call(obj, key()); }
function custom(k) { return this[k] + ":" + k; }
const obj = {x: 41};
console.log(invoke(Object.prototype.hasOwnProperty, obj));
console.log(invoke(custom, obj));
console.log(reads);
