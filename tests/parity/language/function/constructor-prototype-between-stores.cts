// What may run between two stores on a function's prototype object: values that
// run code, variables that hold the function, defines, calls the runtime makes.
const t = (f) => { try { return String(f()); } catch (e) { return e.constructor.name; } };
// (a) values that run code with P at hand: spread, computed key, template, tagged template, class
function c_j01_quiet_literals() {
  function spread() {
    const seen = [], src = { get k() { return 1 } };
    function P() {}
    function hook() { seen.push(t(() => new P().go())); return 'k' }
    P.prototype.box = { ...{ get a() { return hook() } }, P };
    P.prototype.go = function () { return 'go' };
    return seen.join() + new P().go();
  }
  function computed() {
    const seen = [];
    function P() {}
    function hook() { seen.push(t(() => new P().go())); return 'k' }
    P.prototype.box = { [{ toString: hook }]: P };
    P.prototype.go = function () { return 'go' };
    return seen.join() + new P().go();
  }
  function template() {
    const seen = [];
    function P() {}
    P.toString = function () { seen.push(t(() => new this().go())); return 'P' };
    P.prototype.name = `${P}`;
    P.prototype.go = function () { return 'go' };
    return seen.join() + new P().go();
  }
  function tagged() {
    const seen = [];
    function P() {}
    function tag(s, v) { seen.push(t(() => new v().go())); return 1 }
    P.prototype.n = tag`a${P}`;
    P.prototype.go = function () { return 'go' };
    return seen.join() + new P().go();
  }
  function cls() {
    const seen = [];
    function P() {}
    P.prototype.C = class { static x = seen.push(t(() => new P().go())) };
    P.prototype.go = function () { return 'go' };
    return seen.join() + new P().go();
  }
  console.log(spread(), computed(), template(), tagged(), cls());
}
c_j01_quiet_literals();
// (b) an Annex B function in a block, and a name declared twice: the last function counts from the start
function c_j02_declared_twice() {
  function block(c) {
    const seen = [];
    if (c) { function P() { this.a = 1 } P.prototype.go = function () { return 'go' + this.a } }
    seen.push(t(() => new P().go()));
    return seen.join();
  }
  function twice() {
    function P() { this.a = 1 }
    P.prototype.go = function () { return 'go' + this.a };
    function P() { this.a = 2 }
    P.prototype.up = function () { return 'up' + this.a };
    return new P().go() + new P().up();
  }
  function Q() { this.a = 1 }
  Q.prototype.go = function () { return 'go' + this.a };
  function Q() { this.a = 2 }
  console.log(block(1), block(0), twice(), new Q().go());
}
c_j02_declared_twice();
// (c) a variable that gets P later is read by a closure made before; a parameter of the same name; written elsewhere
function c_j03_carrier_everywhere() {
  function earlier() {
    const hold = {}, seen = [];
    hold.get = function () { return x };
    function P() {}
    P.prototype.a = function () { return 'a' };
    var x = P;
    const h = hold.get();
    seen.push(t(() => new h().a()), t(() => new h().go()));
    P.prototype.go = function () { return 'go' };
    return seen.join() + new P().go();
  }
  function param(x) {
    const seen = [], args = arguments;
    function P() {}
    P.prototype.a = function () { return 'a' };
    var x = P;
    seen.push(t(() => new args[0]().go()));
    P.prototype.go = function () { return 'go' };
    return seen.join() + new P().go();
  }
  function written() {
    const seen = [];
    function P() { this.k = 'P' }
    function O() { this.k = 'O' }
    var x = P;
    x = O;
    x.prototype.go = function () { return 'go' + this.k };
    seen.push(t(() => new P().go()), t(() => new O().go()));
    P.prototype.go = function () { return 'late' };
    return seen.join() + new P().go();
  }
  function aliasMoves() {
    const seen = [], q = {};
    function P() {}
    var pp = P.prototype;
    var pp = q;
    pp.go = function () { return 'q' };
    seen.push(t(() => new P().go()));
    P.prototype.go = function () { return 'go' };
    return seen.join() + new P().go() + q.go();
  }
  console.log(earlier(), param(0), written(), aliasMoves());
}
c_j03_carrier_everywhere();
// (d) a define in the window makes the key read-only or an accessor, then the store of that key
function c_j04_define_then_store() {
  function readonly() {
    function P() {}
    Object.defineProperty(P.prototype, 'go', { value: function () { return 'defined' }, writable: false });
    P.prototype.go = function () { return 'stored' };
    P.prototype.up = function () { return 'up' };
    return new P().go() + new P().up();
  }
  function setter() {
    const seen = [];
    function P() {}
    Object.defineProperty(P.prototype, 'go', { set: function (f) { seen.push(t(() => new this.constructor().up())) }, get: function () { return () => 'got' } });
    P.prototype.go = function () { return 'stored' };
    P.prototype.up = function () { return 'up' };
    return seen.join() + new P().go() + new P().up();
  }
  function setterInMap() {
    const seen = [], map = { go: { configurable: true } };
    map.go.set = function (f) { seen.push(t(() => new this.constructor().up())) };
    map.go.get = function () { return () => 'got' };
    function P() {}
    Object.defineProperties(P.prototype, map);
    P.prototype.go = function () { return 'stored' };
    P.prototype.up = function () { return 'up' };
    return seen.join() + new P().go() + new P().up();
  }
  function setterOnF() {
    const seen = [];
    function P() {}
    Object.defineProperty(P, 'mk', { set: function (f) { seen.push(t(() => new this().up())) } });
    P.mk = 1;
    P.prototype.up = function () { return 'up' };
    return seen.join() + new P().up();
  }
  function getterValue() {
    const seen = [];
    function P() {}
    P.prototype.a = function () { return 'a' };
    Object.defineProperty(P.prototype, 'a', { get: function () { seen.push(t(() => new this.constructor().up())); return () => 'got' } });
    P.prototype.b = P.prototype.a;
    P.prototype.up = function () { return 'up' };
    return seen.join() + new P().b() + new P().up();
  }
  function read() {
    const seen = [];
    function P() { this.n = 2 }
    Object.defineProperty(P.prototype, 'x', { get: function () { return this.n } });
    Object.defineProperties(P.prototype, { y: { get: function () { return this.n + 1 }, set: function (v) { this.n = v } } });
    const p = new P(); p.y = 5;
    return p.x + ',' + p.y;
  }
  console.log(readonly(), setter(), setterInMap(), setterOnF(), getterValue(), read());
}
c_j04_define_then_store();
// (e) F.prototype through another name, F.name, F.length
function c_j05_function_props() {
  function alias() {
    const seen = [];
    function P() {}
    const G = P;
    P.prototype.a = function () { return 'a' };
    G.prototype = { b: function () { return 'b' } };
    P.prototype.go = function () { return 'go' };
    return t(() => new P().a()) + new P().b() + new P().go();
  }
  function own() {
    function P(a, b) {}
    P.name = 'Z'; P.length = 9;
    P.prototype.go = function () { return 'go' };
    P.prototype.name = 'n'; P.prototype.length = 7;
    return P.name + P.length + new P().go() + new P().name + new P().length;
  }
  console.log(alias(), own());
}
c_j05_function_props();
// (g) a function that constructs P is run by the runtime: a listener, a sort, a toString, an iterator
function c_j06_runtime_calls() {
  function listener() {
    const seen = [], target = new EventTarget();
    function P() {}
    function run() { seen.push(t(() => new P().go())) }
    target.addEventListener('e', run);
    P.prototype.a = 1;
    target.dispatchEvent(new Event('e'));
    P.prototype.go = function () { return 'go' };
    target.dispatchEvent(new Event('e'));
    return seen.join();
  }
  function sorts() {
    const seen = [];
    function P() {}
    function cmp(a, b) { seen.push(t(() => new P().go())); return a - b }
    [2, 1].sort(cmp);
    P.prototype.go = function () { return 'go' };
    [2, 1].sort(cmp);
    return seen.join();
  }
  function text() {
    const seen = [], o = {};
    function P() {}
    o.toString = function () { seen.push(t(() => new P().go())); return 'o' };
    P.prototype.a = 'x' + o;
    P.prototype.go = function () { return 'go' };
    return seen.join() + new P().a + new P().go();
  }
  function has() {
    const seen = [];
    function P() {}
    P[Symbol.hasInstance] = function () { seen.push(t(() => new this().go())); return true };
    const r = ({}) instanceof P;
    P.prototype.go = function () { return 'go' };
    return seen.join() + r + new P().go();
  }
  console.log(listener(), sorts(), text(), has());
}
c_j06_runtime_calls();
// a class whose code holds P: its static block, its heritage, a method
function c_j08_classes_beside() {
  const seen = [];
  function P() {}
  P.prototype.a = function () { return 'a' };
  class C { static x = seen.push(t(() => new P().a()), t(() => new P().go())) }
  P.prototype.go = function () { return 'go' };
  function Q() {}
  Q.prototype.a = function () { return 'a' };
  class D extends Q { m() { return t(() => this.go()) } }
  seen.push(new D().m());
  Q.prototype.go = function () { return 'go' };
  seen.push(new D().m());
  class E { mk() { return t(() => new R().go()) } }
  function R() {}
  R.prototype.a = 1;
  seen.push(new E().mk());
  R.prototype.go = function () { return 'go' };
  seen.push(new E().mk());
  console.log(seen.join());
}
c_j08_classes_beside();
// the body ends between the stores, or a throw is caught outside
function c_j10_early_exit() {
  function make(n) {
    function P() {}
    P.prototype.a = function () { return 'a' };
    if (n === 1) return 'left';
    if (n === 2) throw new Error('x');
    { P.prototype.b = function () { return 'b' } }
    if (n > 3) { P.prototype.c = function () { return 'c' } }
    P.prototype.d = P.prototype.a;
    return P;
  }
  console.log(make(1), t(() => make(2)));
  for (const n of [3, 4]) { const P = make(n), p = new P(); console.log(p.a(), p.b(), t(() => p.c()), p.d(), 'c' in p) }
}
c_j10_early_exit();
// a loop over a Map or a Set may run code of the program: an iterator, `return`
function c_j11_collection_loops() {
  const seen = [];
  function plain() {
    let sum = 0;
    function P() {}
    P.prototype.a = function () { return 'a' + sum };
    for (const [k, v] of new Map([[1, 2], [3, 4]])) sum += k * v;
    for (const x of new Set([5])) sum += x;
    P.prototype.b = function () { return 'b' + sum };
    return new P().a() + new P().b();
  }
  function held() {
    function P() {}
    P.prototype.a = function () { return 'a' };
    for (const [K] of new Map([[P, 1]])) seen.push(new K().a(), t(() => new K().b()));
    P.prototype.b = function () { return 'b' };
    return new P().b();
  }
  function own() {
    const m = new Map([[1, 2]]);
    m[Symbol.iterator] = function* () { seen.push(t(() => new P().b())); yield [3, 4] };
    function P() {}
    P.prototype.a = function () { return 'a' };
    for (const [k, v] of m) seen.push(k, v);
    P.prototype.b = function () { return 'b' };
    return new P().b();
  }
  function closed() {
    const s = new Set([1]);
    s[Symbol.iterator] = () => ({
      next: () => ({ done: false, value: 7 }),
      return() { seen.push(t(() => new P().b())); return {} },
    });
    function P() {}
    P.prototype.a = function () { return 'a' };
    for (const x of s) { seen.push(x); break }
    P.prototype.b = function () { return 'b' };
    return new P().b();
  }
  console.log(plain(), held(), own(), closed(), seen.join());
}
c_j11_collection_loops();
