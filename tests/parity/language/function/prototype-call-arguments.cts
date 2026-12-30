// The arguments of `o.m(..)` where `m` is stored on a prototype object: a
// missing one is `undefined`, one too many is evaluated and dropped, defaults
// and patterns run in the callee (ECMA-262 13.3.8.1, 10.2.11).
function counts() {
  function P(n) { this.n = n; }
  P.prototype.two = function (a, b) { return this.n + '|' + a + '|' + b };
  P.prototype.zero = function () { return 'zero' };
  const log = [];
  const v = (x) => { log.push(x); return x };
  const p = new P(1);
  console.log(p.two(), p.two(v(1)), p.two(v(2), v(3)), p.two(v(4), v(5), v(6)), p.zero(v(7), v(8)), log.join());
}
counts();
function defaults() {
  function P(n) { this.n = n; }
  P.prototype.d = function (a = 1, b = a + this.n, c = this.n * 2) { return [a, b, c].join() };
  P.prototype.o = function ({ x = 1, y } = { y: 2 }, [z = 3] = []) { return [x, y, z].join() };
  const p = new P(10);
  console.log(p.d(), p.d(5), p.d(undefined, 7), p.d(null, undefined, 0));
  console.log(p.o(), p.o({ x: 4, y: 5 }), p.o(undefined, [6]));
}
defaults();
function order() {
  function P(n) { this.n = n; }
  P.prototype.m = function (a, b) { return this.n + a + b };
  const log = [];
  const at = (s, x) => { log.push(s); return x };
  console.log(at('recv', new P('r')).m(at('a', 'A'), at('b', 'B')), log.join());
  let p = new P('old');
  console.log(p.m((p = new P('new'), p.n), p.n));
  const q = new P('q');
  let r;
  try { r = q.m(at('c', 1), (() => { throw new Error('stop') })(), at('never', 1)) } catch (e) { r = e.message }
  console.log(r, log.join());
}
order();
function alive() {
  function P(s) { this.s = s; }
  P.prototype.join = function (a, b, c) { return this.s.length + a.length + b.v + c.length };
  P.prototype.fill = function (n) { const l = []; for (let i = 0; i < n; i++) l.push({ v: 'x' + i }); return l };
  let sum = 0;
  for (let i = 0; i < 200; i++) {
    sum += Number(new P('s' + i).join('k' + i, new P('').fill(50)[7], new P('').fill(300)).length);
    sum += new P(['a' + i, i]).join([i, i, i], { v: i }, new P('').fill(200));
  }
  console.log(sum);
}
alive();
// The member read of `undefined` / `null` throws before any argument runs.
function nullish() {
  function P(n) { this.n = n; }
  P.prototype.go = function (a) { return this.n + a };
  const log = [];
  const at = (x) => { log.push(x); return x };
  const call = (o, x) => { try { return o.go(at(x)) } catch (e) { return e.constructor.name + (e.message.includes('go') ? ' go' : '') } };
  let lazy;
  const first = lazy || (lazy = new P(8));
  console.log([new P(1), undefined, null, new P(2)].map(call).join(), log.join(), first.go(1) + lazy.go(2));
}
nullish();
