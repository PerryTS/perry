// The method read precedes the arguments (ECMA-262 13.3.6.1): what an argument
// does to the method shows at the next call only. And every other way a call can
// reach another function than the one first stored.
const t = (f) => { try { return String(f()) } catch (e) { return e.constructor.name } };
function inArgument() {
  function P(n) { this.n = n; }
  P.prototype.m = function (a) { return 'first' + a };
  const p = new P(1);
  console.log(p.m((P.prototype.m = function (a) { return 'second' + a }, 1)), p.m(2));
}
inArgument();
function ownInArgument() {
  function P(n) { this.n = n; }
  P.prototype.m = function (a) { return 'proto' + a };
  const p = new P(1);
  console.log(p.m((p.m = function (a) { return 'own' + a }, 1)), p.m(2), new P(2).m(3));
}
ownInArgument();
function deleted() {
  function P(n) { this.n = n; }
  P.prototype.m = function (a) { return 'm' + a };
  const p = new P(1);
  console.log(t(() => p.m(delete P.prototype.m)), t(() => p.m(2)));
}
deleted();
function defined() {
  function P(n) { this.n = n; }
  P.prototype.m = function (a) { return 'm' + a };
  const p = new P(1);
  const def = () => Object.defineProperty(P.prototype, 'm', { get() { return () => 'getter' + this.n } });
  console.log(t(() => p.m(typeof def())), t(() => p.m(2)));
}
defined();
function relinked() {
  function P(n) { this.n = n; }
  P.prototype.m = function (a) { return 'm' + a };
  const p = new P(1), q = new P(2);
  Object.setPrototypeOf(q, { m: (a) => 'elsewhere' + a });
  console.log(p.m(1), q.m(1));
}
relinked();
function computed(k) {
  function P(n) { this.n = n; }
  P.prototype.m = function (a) { return 'm' + a };
  const p = new P(1);
  P.prototype[k] = function (a) { return 'computed' + a };
  console.log(p.m(1));
}
computed('m'); computed('z');
function sameAgain() {
  function P(n) { this.n = n; }
  P.prototype.m = function (a) { return 'm' + a };
  P.prototype.k = P.prototype.m;
  const p = new P(1);
  P.prototype.m = P.prototype.k;
  console.log(p.m(1), p.k(2), p.m === p.k);
}
sameAgain();
