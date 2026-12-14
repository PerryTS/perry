// entries: direct, generic, spread, apply/call/bind, Reflect, new, callbacks, accessors, arity
const out = [], log = (...a) => console.log(...a);
const opaque = (x) => [x][Math.random() > 2 ? 1 : 0];
const mk = (body) => function (a, b) { if (arguments.length >= 2) return body(a, b); return (self) => body(self, a); };
const add = mk((x, y) => x + y);
log('closure', add(1, 2), add(2)(1), opaque(add)(3, 4), opaque(add)(4)(3));
function decl(a, b) { return arguments.length + ':' + a + ':' + b; }
log('decl direct', decl(), decl(1), decl(1, 2), decl(1, 2, 3), decl(undefined), decl(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18));
const d = opaque(decl);
log('decl value', d(), d(1), d(1, 2), d(1, 2, 3), d(undefined), d(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18));
const xs = [1, 2, 3, 4], none = [], hole = [1, , 3];
log('spread', decl(...xs), decl(...none), decl(0, ...xs), decl(...xs, ...xs), decl(...hole), d(...xs), d(...none), d(0, ...hole), decl(...new Set([7, 8])));
log('call', decl.call(null), decl.call(null, 1), decl.call(null, 1, 2, 3), d.call(null, 1, 2, 3), d.call());
log('apply', decl.apply(null), decl.apply(null, null), decl.apply(null, []), decl.apply(null, xs), d.apply(null, hole), d.apply(null, { length: 3, 0: 'q' }));
log('bind', decl.bind(null)(), decl.bind(null, 1)(2), d.bind(null, 1, 2)(3, 4), d.bind(null, 1).bind(null, 2)(3));
log('reflect', Reflect.apply(decl, null, xs), Reflect.apply(d, null, []), Reflect.apply(d, null, { length: 2 }));
function Ctor(a) { this.n = arguments.length; this.a = a; this.nt = new.target === Ctor; }
const C = opaque(Ctor), CE = function (a) { this.n = arguments.length; this.a = a; };
const J = (o) => JSON.stringify(o);
log('new', J(new Ctor()), J(new Ctor(1)), J(new Ctor(1, 2, 3)), J(new C(1, 2)), J(new C(...xs)), J(new CE()), J(new CE(1, 2)), J(new (opaque(CE))(...xs)), J(Reflect.construct(Ctor, xs)), Reflect.construct(CE, [], Ctor) instanceof Ctor);
class Sub extends Ctor { constructor(...a) { super(...a, 9); } } log('super', new Sub(1, 2).n, new Sub().n);
log('native', [5, 6].map(decl), [5].map(function () { return arguments.length; }), Array.from([1, 2], function (x) { return arguments.length + x; }), 'aXb'.replace(/X/, function () { return arguments.length; }), [3, 1, 2].sort(function (a, b) { return arguments.length === 2 ? a - b : 0; }), [1, 2].reduce(function () { return arguments.length; }, 0), JSON.stringify({ a: 1 }, function (k, v) { return arguments.length === 2 ? v : 0; }));
const o = { get g() { return arguments.length; }, set s(v) { this.r = arguments.length + ':' + v; }, m() { return arguments.length; }, ['c' + 1](a) { return arguments.length + '/' + a; }, f: function (a) { return [arguments.length, this === o, a]; } };
o.s = 4; log('object', o.g, o.r, o.m(), o.m(1, 2), o.c1(), o.c1(1, 2), o.f(1, 2, 3), o.f(...xs), opaque(o).m(1), opaque(o).f());
const ac = {}; Object.defineProperty(ac, 'x', { get: function () { return 'g' + arguments.length; }, set: function () { out.push('s' + arguments.length); } }); ac.x = 1; log('accessor', ac.x, out.join());
class K { constructor() { this.n = arguments.length; } m(a) { return arguments.length; } static s() { return arguments.length; } get g() { return arguments.length; } set w(v) { this.v = arguments.length; } #p() { return arguments.length; } p(...a) { return this.#p(...a) + this.#p(1) + this.#p(); } ['k' + 1]() { return arguments.length; } }
const k = new K(1, 2, 3), kk = opaque(k); k.w = 1;
log('class', k.n, k.m(), k.m(1, 2), kk.m(1), kk.m(...xs), K.s(1), opaque(K).s(1, 2), k.g, k.v, k.p(1, 2), k.k1(1), k.m.call(k, 1, 2, 3), K.prototype.m.apply(k, xs), opaque(k.m)(1, 2));
log('props', decl.length, decl.name, mk(0).length, CE.length, typeof add, String(decl).slice(0, 13));
const p = new Proxy(decl, {}); log('proxy', p(1, 2, 3), p(), p(...xs), Reflect.apply(p, null, xs));
setTimeout(function (a) { log('timer', arguments.length, a); }, 1, 'x', 'y');
Promise.resolve(1).then(function () { log('then', arguments.length); });
queueMicrotask(function () { log('micro', arguments.length); });
const tag = function (s) { return s.raw.join('|') + arguments.length; }; log('tag', tag`a${1}b${2}c`, opaque(tag)`x`);
log('optional', opaque(decl)?.(1), o.m?.(1, 2), o.zz?.(1));
log('iife', (function () { return arguments.length; })(1, 2, 3), (function () { return arguments.length; })(...xs));
let side = 0; log('evalorder', decl(1, side++, side++, side++), side);
