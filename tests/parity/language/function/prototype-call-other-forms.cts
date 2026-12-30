// The calls of a method on a prototype object that need more than the body:
// its function object, the whole argument list, or a test of the receiver.
const t = (f) => { try { return String(f()) } catch (e) { return e.constructor.name } };
function whole() {
  function P(n) { this.n = n; }
  P.prototype.rest = function (a, ...r) { return this.n + a + r.length };
  P.prototype.args = function (a) { a = 9; return arguments.length + ':' + arguments[0] };
  P.prototype.spread = function (a, b) { return a + '-' + b };
  P.prototype.callee = function () { return arguments.callee === P.prototype.callee };
  const p = new P(1), l = [1, 2, 3];
  console.log(p.rest(1, 2, 3), p.rest(1), p.args(1, 2), p.spread(...l), p.callee());
}
whole();
function functionObject() {
  function P(n) { this.n = n; }
  let seen = 0;
  P.prototype.self = function me(k) { return k === 0 ? me === P.prototype.self : me(k - 1) };
  P.prototype.capture = function () { return ++seen };
  P.prototype.gen = function* (k) { yield this.n; yield k };
  P.prototype.target = function () { return new.target === undefined };
  P.prototype.make = function () { return new this.target2() };
  P.prototype.target2 = function (again) { this.t = new.target !== undefined; if (!again) this.u = P.prototype.target2.call({}, 1) };
  function declared(k) { return this.n + k }
  P.prototype.declared = declared;
  const p = new P(3);
  console.log(p.self(2), p.capture() + p.capture(), [...p.gen(4)].join(), p.target(), p.make().t, p.declared(1));
  console.log(Object.getPrototypeOf(p.gen(1)) === P.prototype.gen.prototype, P.prototype.gen.length);
}
functionObject();
function receivers() {
  function P(n) { this.n = n; }
  P.prototype.go = function () { return 'go' + this.n };
  const list = [new P(1), undefined, null, 5, 'x', { go: () => 'other' }];
  const call = (o) => t(() => o.go()), maybe = (o) => t(() => o?.go()), opt = (o) => t(() => o.go?.());
  console.log(list.map(call).join(), list.map(maybe).join(), list.map(opt).join());
}
receivers();
