// `F.prototype = {..}`: instances born before it keep the first prototype object,
// the ones after it get the literal; `constructor` is the first object's own key.
const t = (f) => { try { return String(f()); } catch (e) { return e.constructor.name; } };
// 9b: one replacement by a literal while P is private: must become proven
function c_c01_replaced_whole() {
  function P(n) { this.n = n; }
  P.prototype = { constructor: P, eat: function (k) { return k === this.n }, go() { return this.eat(3) } };
  console.log(new P(3).go(), new P(2).go(), new P(1).constructor === P);
}
c_c01_replaced_whole();
// an instance born before the replacement keeps the old prototype
function c_c02_replaced_after_birth() {
  function P(n) { this.n = n; }
  P.prototype.go = function () { return 'old' + this.n };
  const a = new P(1);
  P.prototype = { go: function () { return 'new' + this.n }, eat: function () { return 'eat' } };
  const r = o => t(() => o.go()) + t(() => o.eat());
  console.log(r(a), r(new P(2)));
}
c_c02_replaced_after_birth();
// an alias of the old prototype: later stores through it miss the new one
function c_c03_replaced_alias() {
  function P(n) { this.n = n; }
  var pp = P.prototype;
  P.prototype = { go: function () { return 'new' + this.n } };
  pp.eat = function () { return 'eat' }; P.prototype.tail = function () { return 'tail' };
  const o = new P(1), q = Object.create(pp);
  console.log(t(() => o.go()), t(() => o.eat()), t(() => o.tail()), t(() => q.eat()), t(() => q.go()));
}
c_c03_replaced_alias();

function c_c04_replaced_conditional() {
  function P(n) { this.n = n; }
  P.prototype.go = function () { return 'old' };
  if (P.length === 2) P.prototype = { go: function () { return 'new' } };
  P.prototype.eat = function () { return 'eat' };
  console.log(t(() => new P(1).go()), t(() => new P(1).eat()));
  if (P.length === 1) P.prototype = { go: function () { return 'new' } };
  console.log(t(() => new P(1).go()), t(() => new P(1).eat()));
}
c_c04_replaced_conditional();
// `constructor` is p's first own key, there from its birth; with a literal as F.prototype it is Object's
function c_j07() {
  function Parser(n) { this.n = n }
  Parser.prototype.copy = function () { return new this.constructor(this.n + 1) };
  Parser.prototype.go = function () { return 'go' + this.n };
  console.log(new Parser(1).copy().go(), Parser.prototype.constructor === Parser, new Parser(1).constructor.name);
  for (const k in Parser.prototype) console.log(k);
  console.log(Object.getOwnPropertyNames(Parser.prototype).join(), Object.keys(Parser.prototype).join());
  function Lit() {}
  Lit.prototype = { go: function () { return 'lit' }, copy: function () { return new this.constructor() } };
  console.log(new Lit().go(), Lit.prototype.constructor === Object, typeof new Lit().copy().go, Object.getOwnPropertyNames(Lit.prototype).join());
  function Back() {}
  Back.prototype = { constructor: Back, go: function () { return 'back' } };
  console.log(new Back().constructor === Back, new new Back().constructor().go());
  function Moved() {}
  Moved.prototype.constructor = Lit;
  Moved.prototype.go = function () { return new this.constructor().go() };
  console.log(new Moved().go(), Object.getOwnPropertyNames(Moved.prototype).join());
}
c_j07();
