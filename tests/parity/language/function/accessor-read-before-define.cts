// A getter or setter defined after the class: a read before the define finds
// nothing, a store before it makes an own property (10.1.8.1, 10.1.9.2).
// the getter is read before Object.defineProperty has installed it
function c_m5_accessor_before_define() {
  class P { constructor(n) { this.n = n | 0; } }
  function f(o) { return typeof o.x + '|' + (o.x + 1) + '|' + (o.x ?? 'none') + '|' + (o.x ? 't' : 'f') + '|' + (o.x === undefined) }
  const a = new P(3);
  console.log(f(a));
  Object.defineProperty(P.prototype, 'x', { get: function () { return this.n }, configurable: true });
  console.log(f(a));
}
c_m5_accessor_before_define();
// the store runs before the setter exists: it makes an own property
function c_m8_setter_before_define() {
  class P { constructor() { this.n = 1; } }
  function put(o, v) { o.x = v }
  const a = new P(); put(a, 5);
  Object.defineProperty(P.prototype, 'x', { set: function (v) { console.log('set', v) }, configurable: true });
  const b = new P(); put(b, 6);
  console.log(a.x, b.x, Object.keys(a).join(), Object.keys(b).join());
}
c_m8_setter_before_define();
// the class body has the getter; the setter comes with a later define, and the other way round
function c_k03_accessor_halves() {
  class P { constructor() { this.n = 1 } get x() { return this.n } set y(v) { this.n = v } }
  function put(o, v) { try { o.x = v } catch (e) { return e.constructor.name } return o.n }
  function get(o) { return o.y }
  const a = new P(); console.log(put(a, 5), get(a));
  Object.defineProperty(P.prototype, 'x', { set: function (v) { this.n = v * 2 } });
  Object.defineProperty(P.prototype, 'y', { get: function () { return 'y' + this.n } });
  console.log(put(a, 6), get(a), a.x);
  const lit = { get z() { return 'z' } }, o = Object.create(lit);
  console.log(o.z);
  const later = {}, q = Object.create(later);
  const rz = o => o.z; console.log(rz(q));
  Object.defineProperty(later, 'z', { get: function () { return 'later' } });
  console.log(rz(q));
}
c_k03_accessor_halves();
