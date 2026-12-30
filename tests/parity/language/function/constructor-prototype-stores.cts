// Keys stored one by one on a function's prototype object: a call before a
// store throws, a call after it runs the stored function, whatever the code in
// between does with the function (ECMA-262 10.2.5, 10.1.9.2, 10.1.8.1).
const t = (f) => { try { return String(f()); } catch (e) { return e.constructor.name; } };
// must become proven
function c_a01_plain() {
  function P(n) { this.n = n; }
  P.prototype.eat = function (k) { return k === this.n };
  P.prototype.go = function () { return this.eat(3) };
  console.log(new P(3).go(), new P(2).go());
}
c_a01_plain();
// must become proven: function expression, alias, statics, code between that cannot reach P, chained store, read of a stored key, a symbol store under if
function c_a02_alias_acorn() {
  var K = function K(l) { this.l = l; }; var types = { a: new K('a'), b: new K('b') };
  var P = function P(n) { this.n = n; };
  P.mk = function (n) { return new this(n) };
  var pp = P.prototype;
  pp.raise = function (m) { return 'raise ' + m + this.n };
  pp.again = pp.raise;
  var list = []; for (var i = 0; i < 3; i++) list.push(new RegExp('x' + i).source);
  types.a.up = function () { return this.l };
  pp.on = pp.add = function () { return 'on ' + late };
  if (typeof Symbol !== 'undefined') pp[Symbol.iterator] = function* () { yield this.n };
  var pq = P.prototype;
  pq.go = function () { return this.again('x') + this.on() + this.add() + types.a.up() };
  P.self = { P: P };
  var late = list.join('');
  function outer(n) { return P.mk(n) }
  console.log(outer(4).go(), [...new P(7)].join(), P.self.P === P);
}
c_a02_alias_acorn();
// new P() between two stores: go is there, eat is not
function c_b01_new_between() {
  function P(n) { this.n = n; }
  P.prototype.go = function () { return 'go' + t(() => this.eat()) };
  const a = new P(1); console.log(a.go());
  P.prototype.eat = function () { return 'eat' + this.n };
  console.log(a.go());
}
c_b01_new_between();
// a hoisted function that constructs P is called first
function c_b02_hoisted_early() {
  function mk(n) { return new P(n) }
  console.log(t(() => mk(1).go()));
  function P(n) { this.n = n; }
  P.prototype.go = function () { return 'go' + this.n };
  console.log(t(() => mk(2).go()));
}
c_b02_hoisted_early();
// the function that constructs P hides in an object called by code that never names P
function c_b03_via_object() {
  function P(n) { this.n = n; }
  const reg = { make: function (n) { return new P(n) } };
  function run(r) { return t(() => r.make(1).go()) }
  console.log(run(reg));
  P.prototype.go = function () { return 'go' + this.n };
  console.log(run(reg));
}
c_b03_via_object();
// P called without new hands out an instance; Object.create reaches the prototype
function c_b04_called_without_new() {
  function P(n) { if (!(this instanceof P)) return new P(n); this.n = n; }
  const a = P(1), b = Object.create(P.prototype);
  console.log(t(() => a.go()), t(() => b.go()));
  P.prototype.go = function () { return 'go' + this.n };
  console.log(t(() => a.go()), t(() => b.go()), t(() => P(5).go()));
}
c_b04_called_without_new();

function c_b05_reflect_construct() {
  function P(n) { this.n = n; }
  function Q() {}
  const a = Reflect.construct(Q, [], P);
  console.log(t(() => a.go()));
  P.prototype.go = function () { return 'go' };
  console.log(t(() => a.go()), t(() => Reflect.construct(Q, [], P).go()));
}
c_b05_reflect_construct();

function c_b06_extends_between() {
  function P(n) { this.n = n; }
  class X extends P { r() { return t(() => this.go()) } }
  console.log(new X(1).r());
  P.prototype.go = function () { return 'go' + this.n };
  console.log(new X(2).r());
}
c_b06_extends_between();

function c_d02_setproto() {
  const base = { go: function () { return 'base' }, up: function () { return 'up' } };
  function P(n) { this.n = n; }
  Object.setPrototypeOf(P.prototype, base);
  P.prototype.go = function () { return 'own' + this.n };
  console.log(new P(1).go(), new P(1).up());
  delete P.prototype.go;
  console.log(new P(1).go());
}
c_d02_setproto();
// the new parent has a setter: the later store runs it, P gets no own key and the setter sees P.prototype
function c_d03_setproto_setter() {
  let seen = '';
  const base = { set go(v) { seen += t(() => new this.constructor(9).eat()); }, get go() { return function () { return 'getter' } } };
  function P(n) { this.n = n; }
  P.prototype.eat = function () { return 'eat' + this.n };
  Object.setPrototypeOf(P.prototype, base);
  P.prototype.go = function () { return 'own' };
  P.prototype.after = function () { return 'after' };
  console.log(new P(1).go(), seen, Object.getOwnPropertyNames(P.prototype).join());
}
c_d03_setproto_setter();

function c_d04_object_create() {
  function B(n) { this.n = n; }
  B.prototype.base = function () { return 'base' + this.n };
  function P(n) { B.call(this, n); }
  P.prototype = Object.create(B.prototype, { constructor: { value: P } });
  P.prototype.go = function () { return 'go ' + this.base() };
  console.log(new P(3).go(), new P(1) instanceof B);
}
c_d04_object_create();

function c_e01_conditional_store() {
  function P(n) { this.n = n; }
  P.prototype.eat = function () { return 'eat' };
  if (process.argv.length > 99) P.prototype.go = function () { return 'never' };
  P.prototype.tail = function () { return 'tail' };
  const o = new P(1);
  console.log(t(() => o.go()), o.eat(), o.tail());
}
c_e01_conditional_store();

function c_e02_computed_store() {
  function P(n) { this.n = n; }
  P.prototype.eat = function () { return 'eat' };
  for (const k of 'go,eat'.split(',')) P.prototype[k] = function () { return 'by ' + k };
  P.prototype.tail = function () { return 'tail' };
  const o = new P(1);
  console.log(o.go(), o.eat(), o.tail());
}
c_e02_computed_store();
// the second value throws inside a try: the store never runs, the instance is made later
function c_f01_throw_half_way() {
  function P(n) { this.n = n; }
  P.prototype.eat = function () { return 'eat' };
  try { P.prototype.go = nothing.here; P.prototype.tail = function () { return 'tail' } } catch (e) { console.log(e.constructor.name) }
  P.prototype.last = function () { return 'last' };
  const o = new P(1);
  console.log(o.eat(), t(() => o.go()), t(() => o.tail()), o.last());
}
c_f01_throw_half_way();

function c_f02_return_half_way() {
  function lib(early, keep) {
    function P(n) { this.n = n; }
    keep.push(function (n) { return new P(n) });
    P.prototype.eat = function () { return 'eat' };
    if (early) return P;
    P.prototype.go = function () { return 'go' };
    return P;
  }
  const k = []; const A = lib(true, k), B = lib(false, k);
  console.log(t(() => new A(1).go()), t(() => new B(1).go()), t(() => k[0](1).go()), t(() => k[1](1).eat()));
}
c_f02_return_half_way();
// one body, two runs: each run has its own P; the first run's P must not vouch for the second
function c_f03_body_runs_twice() {
  const out = [];
  function lib(probe) {
    function P(n) { this.n = n; }
    P.prototype.eat = function () { return 'eat' + this.n };
    if (probe) out.push(t(() => new P(0).go()));
    P.prototype.go = function () { return this.eat() + 'go' };
    return P;
  }
  const A = lib(false), B = lib(true);
  console.log(new A(1).go(), new B(2).go(), out.join());
}
c_f03_body_runs_twice();
// both functions are possible targets
function c_g01_replaced_later() {
  function P(n) { this.n = n; }
  P.prototype.go = function () { return 'one' + this.n };
  const o = new P(1), r = x => x.go(); console.log(r(o));
  P.prototype.go = function () { return 'two' + this.n }; console.log(r(o));
  delete P.prototype.go; try { r(o) } catch (e) { console.log(e.constructor.name) }
}
c_g01_replaced_later();

function c_g02_own_key_shadows() {
  function P(n) { this.n = n; }
  P.prototype.go = function () { return 'proto' + this.n };
  const r = x => x.go(), a = new P(1), b = new P(2);
  b.go = function () { return 'own' + this.n };
  console.log(r(a), r(b)); delete b.go; console.log(r(b));
}
c_g02_own_key_shadows();

function c_g03_redefined() {
  function P(n) { this.n = n; }
  P.prototype.go = function () { return 'data' + this.n };
  const r = x => x.go(), a = new P(1); console.log(r(a));
  Object.defineProperty(P.prototype, 'go', { get: function () { return function () { return 'getter' + this.n } }, configurable: true });
  console.log(r(a));
}
c_g03_redefined();
// The same at the top level of the module.
// must become proven
function P(n) { this.n = n; }
P.prototype.eat = function (k) { return k === this.n };
P.prototype.go = function () { return this.eat(3) };
console.log(new P(3).go(), new P(2).go());
