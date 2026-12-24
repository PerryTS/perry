// bodies: defaults, rest, capture, writes, shadowing, eval, async, generator, this, recursion, throw
const opaque = (x) => [x][Math.random() > 2 ? 1 : 0], log = (...a) => console.log(...a);
const xs = [1, 2, 3];
function T(name, f) { const g = opaque(f); let r = []; for (const c of [() => f(), () => f(undefined), () => f(1), () => f(1, 2, 3), () => g(), () => g(1, 2), () => g(...xs), () => f(...xs), () => g.apply(opaque({ q: 1 }), xs)]) { try { r.push(String(c())); } catch (e) { r.push(e.name); } } log(name, r.join(' ')); }
function dflt(a = arguments.length, b = a + 1) { return a + ',' + b + ',' + arguments.length; } T('default uses length', dflt);
function dflt0(a, b = arguments[0]) { return b + ',' + arguments.length; } T('default uses element', dflt0);
function dflt1(a = arguments[1], b) { return a + ',' + b + ',' + arguments.length; } T('default element in first param', dflt1);
function dflt2(a = arguments, b) { return (a === arguments) + ',' + b + ',' + arguments.length; } T('default is the arguments object', dflt2);
class D { m(a, b = arguments[0]) { return b + ',' + arguments.length; } n(a = arguments.length) { return a + ',' + arguments.length; } } const dd = new D(); log('method defaults', dd.m(5), dd.m(5, 6, 7), dd.n(), dd.n(undefined, 1), opaque(dd).m(8), opaque(dd).n());
function rest(a, ...r) { return arguments.length + '/' + r.length; } T('rest', rest);
function capA() { return (() => arguments.length)(); } T('arrow captures', capA);
function capB(a) { return () => arguments.length + ':' + a; } log('escaping arrow', capB()(), capB(1, 2)(), opaque(capB)(1, 2, 3)());
function wlen(a) { arguments.length = 7; return arguments.length; } T('write length', wlen);
function wlen2(a) { arguments.length++; return arguments.length; } T('update length', wlen2);
function dlen(a) { delete arguments.length; return arguments.length; } T('delete length', dlen);
function rebind(a) { arguments = [1, 2, 3, 4, 5]; return arguments.length; } T('rebind', rebind);
function useObj(a) { return arguments.length + typeof arguments + Object.keys(arguments).length; } T('object use', useObj);
function idx(a) { return arguments.length + ':' + arguments[0]; } T('index', idx);
function dynk(a) { const k = opaque('length'); return arguments[k] + arguments.length; } T('computed length', dynk);
function shadowV(a) { var arguments = { length: 'v' }; return arguments.length; } T('var shadow', shadowV);
function shadowP(arguments) { return arguments && arguments.length; } T('param shadow', shadowP);
function inner(a) { function i() { return arguments.length; } return i(1, 2, 3, 4) * 10 + arguments.length; } T('nested', inner);
function ev(a) { return eval('arguments.length') + arguments.length; } T('direct eval', ev);
function ev2(a) { const n = arguments.length; return n + eval('arguments[0]'); } T('direct eval element', ev2);
function mut(a) { a = 9; return arguments.length + ':' + a; } T('param written', mut);
function self() { return (this === undefined || this === globalThis ? 'g' : this.q) + arguments.length; } T('this', self);
function strictT() { 'use strict'; return (this === undefined ? 'u' : this.q) + arguments.length; } T('strict this', strictT);
function nt() { return (new.target ? 'n' : 'c') + arguments.length; } T('new.target', nt);
function rec(n) { return n === 0 ? 'r' + arguments.length : rec(n - 1, 0, 0); } log('recursion', rec(3), opaque(rec)(2));
function arith(a) { return [arguments.length + 1, arguments.length * 2, arguments.length | 0, arguments.length === 1, arguments.length > 0, !arguments.length, -arguments.length, arguments.length + 'x', Object.is(arguments.length, 0), typeof arguments.length].join(); } T('arith', arith);
function sw() { switch (arguments.length) { case 0: return 'zero'; case 1: return 'one'; default: return 'many'; } } T('switch', sw);
function loop() { let s = 0; for (let i = 0; i < arguments.length; i++) s += i; return s; } T('loop', loop);
function tr() { try { if (arguments.length > 1) throw new TypeError('x'); return 'ok'; } catch (e) { return e.name + arguments.length; } finally { arguments.length; } } T('try', tr);
function dup(a, a2, b) { var a = a; return a + ':' + arguments.length; } T('var param', dup);
function many(a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p, q, r) { return arguments.length + ':' + r; } T('many params', many); log(many(...Array.from({ length: 20 }, (_, i) => i)), opaque(many)(...Array.from({ length: 18 }, (_, i) => i)));
async function as(a) { await null; return arguments.length + ':' + a; } const asE = async function (a) { const n = arguments.length; await null; return n + arguments.length; };
function* gen(a) { yield arguments.length; yield a; return arguments.length; } async function* ag() { yield arguments.length; await null; yield arguments.length; }
async function noawait() { return arguments.length; }
log('generator', [...gen()].join(), [...gen(1, 2)].join(), [...opaque(gen)(1, 2, 3)].join(), [...gen(...xs)].join());
(async () => { log('async', await as(), await as(1, 2), await opaque(as)(1), await asE(1, 2), await opaque(asE)(...xs), await noawait(1), await opaque(noawait)(1, 2)); const r = []; for await (const v of ag(1, 2)) r.push(v); for await (const v of opaque(ag)(...xs)) r.push(v); log('async gen', r.join()); })();
function thrower(a) { if (arguments.length === 2) throw new Error('two'); return arguments.length; }
const te = function teE() { throw new Error('e' + arguments.length); }; function thisT() { 'use strict'; void this; throw new Error('t' + arguments.length); }
for (const f of [() => thrower(1, 2), () => opaque(thrower)(1, 2), () => thrower(...[1, 2]), () => te(1), () => opaque(te)(1, 2), () => thisT(1), () => opaque(thisT)(1, 2)]) try { f(); } catch (e) { const names = e.stack.split('\n').slice(1).map((l) => (l.match(/at (?:Object\.)?(\w+) /) || [])[1]).filter((n) => /^(thrower|teE|te|thisT)$/.test(n)); log('stack', e.message, names.length, names[0]); }
// GC across calls: heap arguments stay live and current
function keep(a, b) { const junk = []; for (let i = 0; i < 50; i++) junk.push({ i, s: 'x' + i }); return a.v + b.v + arguments.length + junk.length; }
let acc = 0; const K2 = opaque(keep); for (let i = 0; i < 20000; i++) { acc += K2({ v: i }, { v: 1 }); acc += keep({ v: i }, { v: 2 }, { v: 3 }); acc += keep(...[{ v: 1 }, { v: i }]); } log('gc', acc);
