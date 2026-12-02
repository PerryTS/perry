class X { m() { return 1; } }
class B { m() { return 2; } }
class A { zqm() { return new B(); } }
const any_a = A;
const k = "éprototype".substring(1);
let x = new X();
if (Date.now() >= 0) x = any_a[k].zqm();
console.log(x.m());
