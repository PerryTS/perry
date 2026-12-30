// A method stored on a class's prototype after the class body, on a literal in
// place of a constructor function's prototype, and one read through subclasses.
class A {
  n;
  constructor(n) { this.n = n; }
  own(k) { return this.n + k }
}
A.prototype.late = function (k) { return this.own(k) * 2 };
A.prototype.chain = function () { return this.late(1) + this.late(2) };
class B extends A {
  constructor(n) { super(n * 10); }
  own(k) { return this.n - k }
}
console.log(new A(3).late(1), new A(3).chain(), new B(3).late(1), new B(3).chain());
const mixed = [new A(1), new B(1)];
console.log(mixed.map((x) => x.late(4)).join());
function literal() {
  function P(n) { this.n = n; }
  P.prototype = { go: function (k) { return this.eat(k) + 1 }, eat: function (k) { return this.n * k } };
  console.log(new P(4).go(5), new P(4).constructor === Object);
}
literal();
function base() {
  function P(n) { this.n = n; }
  P.prototype.name = function () { return 'P' + this.n };
  P.prototype.hello = function () { return 'hello ' + this.name() };
  class Q extends P { name() { return 'Q' + this.n } }
  class R extends P { }
  console.log(new P(1).hello(), new Q(2).hello(), new R(3).hello());
}
base();
