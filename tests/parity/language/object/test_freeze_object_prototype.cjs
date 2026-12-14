// Object.freeze(Object.prototype) writes no value and adds no key: later
// writes fail. Sloppy code: the stores have no effect and throw nothing.
// A [[Set]] of a key Object.prototype owns (toString, valueOf) creates no
// own key on an object that inherits it (OrdinarySet); a new key does.
// A definition (defineProperty, a literal key) is not refused.
var o = {};
Object.freeze(Object.prototype);
console.log("frozen", Object.isFrozen(Object.prototype));
o.toString = function () { return "mine"; };
console.log("own toString", Object.prototype.hasOwnProperty.call(o, "toString"), String(o));
o.fresh = 1;
console.log("fresh", o.fresh, Object.keys(o).join());
Object.prototype.added = 2;
console.log("added", Object.prototype.added, o.added);
Object.prototype.toString = function () { return "replaced"; };
console.log("proto toString", String({}));
function F() { this.valueOf = function () { return 5; }; this.b = 1; }
var f = new F();
console.log("ctor", Object.prototype.hasOwnProperty.call(f, "valueOf"), f.b, Object.keys(f).join());
Object.defineProperty(o, "valueOf", { value: function () { return 7; }, writable: true, configurable: true, enumerable: true });
console.log("defined", +o);
var lit = { toString: function () { return "lit"; } };
console.log("literal", String(lit));
