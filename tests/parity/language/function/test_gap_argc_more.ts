// more cases: eval, numeric uses, writes, many args, recursion, new, accessors, native callbacks, proxy, async/gen, GC
const opaque = (x) => [x][Math.random() > 2 ? 1 : 0], log = (...a) => console.log(...a);
const xs = [1, 2, 3], A = (n) => Array.from({ length: n }, (_, i) => i + 1);
function ev(a) { return eval("arguments.length"); } function ev2() { return eval("arguments.length + 1") + arguments.length; }
function ev3() { return arguments.length + eval("var z = 5; z"); } function ev4() { const f = () => eval("arguments.length"); return f() + arguments.length; }
log("eval", ev2(), ev2(1, 2), ev3(1), ev4(1, 2, 3));
function num() { const n = arguments.length; let s = 0; for (let i = 0; i < arguments.length; i++) s += i; return [n + 1, n * 1.5, n - 5, n / 2, n % 2, n ** 2, n < 3, n >= 2, n === 2, n == "2", s, String(n), n + "", `${arguments.length}`, JSON.stringify({ n }), [n].concat(arguments.length).join("-"), n | 0, ~n, -n, +n, Math.max(n, 1), Number.isInteger(n), typeof n, Object.is(n, 0), arguments.length ? "t" : "f"].join(); }
log("numeric", num(), num(1), num(1, 2, 3), opaque(num)(...A(17)), num(...A(40)));
function retn() { return arguments.length; } function store() { const o = { n: arguments.length }; const a = [arguments.length, arguments.length]; globalThis.__g = arguments.length; return [o.n, a.join(), globalThis.__g, typeof o.n].join(); }
log("return/store", retn(), retn(1), opaque(retn)(1, 2), store(), store(1), opaque(store)(1, 2, 3), retn() + retn(1) * 3);
function bound(x) { const r = []; for (let i = arguments.length; i > 0; i--) r.push(i); return r.length + ":" + r.join(""); } log("loop", bound(), bound(1, 2, 3), opaque(bound)(...A(5)));
function elems(a, b) { return arguments.length + ":" + arguments[0] + ":" + arguments[1] + ":" + arguments[5] + ":" + (arguments.length > 1 ? arguments[arguments.length - 1] : "n"); } log("elements", elems(), elems(1), elems(1, 2, 3), opaque(elems)(...A(7)));
function wl(a) { arguments.length = 2; return [arguments.length, arguments[0], arguments[1], Array.prototype.slice.call(arguments).length].join(); } log("write", wl(), wl(1), wl(1, 2, 3), opaque(wl)(5));
function inc(a) { arguments.length++; arguments.length += 2; return arguments.length; } log("incr", inc(), inc(1, 2), opaque(inc)(1));
function pre() { return --arguments.length; } log("predec", pre(1, 2, 3), opaque(pre)());
function gen(n) { return n <= 0 ? arguments.length : gen(n - 1) + arguments.length; } log("recursion", gen(0), gen(5), opaque(gen)(3, 9, 9));
function mk() { return arguments.length; } log("many", mk(...A(0)), mk(...A(1)), mk(...A(16)), mk(...A(17)), mk(...A(100)), opaque(mk)(...A(17)), opaque(mk)(...A(300)), mk.apply(null, A(1000)));
function F() { this.n = arguments.length; } function G(a) { if (!new.target) return "call" + arguments.length; this.n = arguments.length; }
log("new", new F().n, new F(1, 2).n, new (opaque(F))(...A(20)).n, new G().n, G(1), Reflect.construct(F, A(33)).n, Reflect.construct(G, [], F).n);
const o = { get g() { return arguments.length; }, set s(v) { this.r = arguments.length; }, m(a) { return arguments.length; }, get ["h"]() { return arguments.length + 1; } };
o.s = 3; log("accessors", o.g, o.r, o.h, o.m(), opaque(o).m(1, 2), Object.getOwnPropertyDescriptor(o, "g").get.call(null, 1, 2), Object.getOwnPropertyDescriptor(o, "s").set.call(o, 1, 2, 3), o.r);
log("native", A(3).map(function () { return arguments.length; }).join(), A(3).filter(function () { return arguments.length === 3; }).length, A(4).reduce(function () { return arguments.length; }), [3, 1, 2].sort(function () { return arguments.length - 2; }).join(), new Map([[1, 2]]).forEach(function () { log("map cb", arguments.length); }), A(2).forEach(function () { log("fe", arguments.length); }), Array.from({ length: 2 }, function () { return arguments.length; }).join(), "ab".replace(/b/g, function () { return arguments.length; }), A(3).findLast(function () { return arguments.length > 2; }));
setTimeout(function () { log("timeout", arguments.length); }, 1); setTimeout(function () { log("timeout args", arguments.length); }, 1, 1, 2, 3); setImmediate(function () { log("immediate", arguments.length); }, 5);
Promise.resolve(1).then(function () { log("then", arguments.length); }); Promise.reject(1).catch(function () { log("catch", arguments.length); }); new Promise(function (res) { log("executor", arguments.length); res(); }); Promise.resolve().finally(function () { log("finally", arguments.length); });
function ap() { return arguments.length; } const px = new Proxy(ap, { apply(t, th, args) { return "proxy" + args.length + t.apply(th, args) + Reflect.apply(t, th, [...args, 0]); }, construct(t, args) { return { n: args.length }; } });
log("proxy", px(), px(1, 2), opaque(px)(...xs), new px(1, 2, 3).n, new px().n, Reflect.apply(px, null, A(20)));
async function as() { await null; return arguments.length; } async function as2() { const n = arguments.length; await null; return n * 10 + arguments.length; } function* g1() { yield arguments.length; yield arguments.length * 2; } async function* ag() { yield arguments.length; }
(async () => { log("async", await as(), await as(1, 2), await opaque(as)(...A(20)), await as2(1), [...g1()].join(), [...opaque(g1)(1, 2)].join(), await ag(1, 2, 3).next().then((r) => r.value)); })();
const tmpl = function (s) { return arguments.length + ":" + s.length; }; log("tagged", tmpl`a${1}b${2}c`, tmpl`x`); const bf = ap.bind(null, 1, 2); log("bind", bf(), bf(3), opaque(bf)(...xs), ap.bind(null)(), new ((function () { this.n = arguments.length; }).bind(null, 1))(2).n);
const ctrs = []; class P { constructor() { this.n = arguments.length; } static s() { return arguments.length; } m() { return arguments.length; } } class Q extends P { constructor() { super(...arguments, 1); } m() { return super.m(...arguments) + arguments.length; } } log("class", new P(1, 2).n, new Q(1, 2, 3).n, new Q().m(1), P.s(1, 2), opaque(P).s(), opaque(new Q).m(1, 2, 3));
function keepCross() { const junk = []; for (let i = 0; i < 40; i++) junk.push({ i, s: "x" + i, a: [i] }); return arguments.length + junk.length + junk[39].i; }
function keepHeap(a, b, c) { const t = []; for (let i = 0; i < 30; i++) t.push({ i }); return a.v + b.v + (c ? c.v : 0) + arguments.length + t.length; }
let acc = 0; const K = opaque(keepCross), H = opaque(keepHeap); for (let i = 0; i < 6000; i++) { acc += keepCross() + K(...A(i % 20)) + H({ v: i }, { v: 1 }) + keepHeap({ v: i }, { v: 2 }, { v: 3 }) + H(...[{ v: i }, { v: 1 }, { v: 5 }, 7]) + keepHeap.apply(null, [{ v: 1 }, { v: i }]) + [1, 2, 3].map(keepCross).length + Reflect.apply(K, null, A(3)); } log("gc", acc);
function tree(d) { return d <= 0 ? { n: arguments.length } : { l: tree(d - 1), r: tree(d - 1, 0), n: arguments.length }; } function cnt(t) { return t.l ? cnt(t.l) + cnt(t.r) + t.n : t.n; }
let tc = 0; for (let i = 0; i < 300; i++) tc += cnt(tree(8)) + cnt(opaque(tree)(5, 1, 2)); log("arena rec", tc, cnt(tree(0)), cnt(tree(2)));
