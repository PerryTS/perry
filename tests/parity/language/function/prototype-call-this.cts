// `o.m()` of a function expression stored on a prototype object: the receiver
// is `this`, evaluated once and before the arguments (ECMA-262 13.3.6.1,
// 10.2.1.2). Each case prints one line.
function receiver() {
  function P(n) { this.n = n; }
  P.prototype.get = function () { return this.n };
  P.prototype.same = function () { return this === this.self() };
  P.prototype.self = function () { return this };
  P.prototype.up = function () { this.n++; return this };
  let made = 0;
  const mk = () => { made++; return new P(made) };
  console.log(mk().get(), mk().same(), mk().up().up().get(), made);
}
receiver();
function strict() {
  function P(n) { this.n = n; }
  P.prototype.get = function () { 'use strict'; return typeof this + this.n };
  P.prototype.go = function () { 'use strict'; return this.get() };
  console.log(new P(4).go());
}
strict();
function arrows() {
  function P(n) { this.n = n; }
  P.prototype.arrow = (a) => a + 1;
  P.prototype.inner = function (k) { return [1, 2].map((x) => x * k + this.n) };
  P.prototype.go = function () { return this.arrow(1) + ':' + this.inner(3) };
  console.log(new P(10).go());
}
arrows();
function recursion() {
  function P() { this.d = 0; }
  P.prototype.fib = function (n) { return n < 2 ? n : this.fib(n - 1) + this.fib(n - 2) };
  P.prototype.even = function (n) { return n === 0 ? true : this.odd(n - 1) };
  P.prototype.odd = function (n) { return n === 0 ? false : this.even(n - 1) };
  P.prototype.deep = function () { this.d++; return this.deep() + 1 };
  const p = new P();
  let r = 'none';
  try { p.deep() } catch (e) { r = e.constructor.name }
  console.log(p.fib(15), p.even(101), p.odd(101), r, p.d > 500);
}
recursion();
function throwing() {
  function P(n) { this.n = n; }
  P.prototype.bad = function (m) { throw new RangeError(m + this.n) };
  P.prototype.go = function () { try { return this.bad('x') } catch (e) { return e.name + e.message } finally { this.n = 0 } };
  const p = new P(5);
  console.log(p.go(), p.n);
}
throwing();
function construct() {
  function P(n) { this.n = n; this.init(2); }
  P.prototype.init = function (k) { this.k = this.n * k };
  P.prototype.copy = function () { return new P(this.k) };
  console.log(new P(3).k, new P(3).copy().k);
}
construct();
function results() {
  function P(n) { this.n = n; }
  P.prototype.num = function (a) { return a * 2.5 };
  P.prototype.int = function (a) { return a | 0 };
  P.prototype.str = function (a) { return a + 's' };
  P.prototype.yes = function (a) { return a > 1 };
  P.prototype.none = function () { };
  P.prototype.big = function (a) { return a + 1n };
  const p = new P(1);
  console.log(p.num(3), p.int(7.9), p.str('a'), p.yes(2) ? 'y' : 'n', p.none(), p.big(4n));
  console.log(p.num('4'), p.int('5'), p.str(6), !p.yes('0'), 1 / p.num(-0), p.int(NaN));
}
results();
