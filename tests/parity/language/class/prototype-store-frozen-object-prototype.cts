// The same with `Object.prototype` frozen: a name it owns stays inherited.
Object.freeze(Object.prototype);
class P { constructor(n) { this.n = n; } }
P.prototype.toString = function () { return 'own ' + this.n };
P.prototype.go = function () { return 'go ' + this.toString() };
console.log(new P(3).toString());
console.log(new P(4).go());
class Q {}
Q.prototype.valueOf = function () { return 'own'; };
function F() {}
F.prototype.valueOf = function () { return 'own'; };
F.prototype.isPrototypeOf = function () { return 'own'; };
F.prototype.go = function () { return 'go' + this.isPrototypeOf(this); };
console.log(typeof new Q().valueOf(), typeof new F().valueOf(), new F().go(), Object.keys(F.prototype).join());
class S {}
S.toString = function () { return 'own'; };
S.mk = function () { return 'mk'; };
console.log(String(S.toString()).slice(0, 5), S.mk());
