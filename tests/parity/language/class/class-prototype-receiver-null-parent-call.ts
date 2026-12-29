class NullChild extends null { own() { return 53; } }
console.log(Object.getPrototypeOf(NullChild.prototype) === null, NullChild.prototype.own());
class Q { own() { return 54; } }
console.log(Q.prototype.own());
