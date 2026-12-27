// A closure in a parameter default sees the bindings of later patterns; a default and a shorthand alone make the arguments object.
function t(f: any) { try { console.log(f()); } catch (e: any) { console.log(String(e)); } }
function f(g: any = () => a, [a]: any = [7]) { return g(); } t(() => f(undefined, [1])); t(() => f()); t(() => f(() => 3, [1]));
const h = (g: any = () => b + c, { b, d: [c] }: any) => g(); t(() => h(undefined, { b: 2, d: [3] }));
function i(g: any = () => r, ...[r]: any[]) { return g(); } t(() => i(undefined, 4));
function j(x: any = a1, [a1]: any) { return x; } t(() => j(undefined, [1]));
class K { g: any; constructor(g: any = () => a, [a]: any = [8]) { this.g = g; } m(g: any = () => a, { a }: any) { return g(); } } t(() => new K().g()); t(() => new K().m(undefined, { a: 5 }));
function w(g: any = (v: any) => { a = v; }, [a]: any) { g(9); return a; } t(() => w(undefined, [1]));
function sh() { return { arguments }; } t(() => (sh as any)(1, 2).arguments.length);
const sh2 = function () { const o = { arguments, z: 1 }; return o.arguments[0]; }; t(() => (sh2 as any)(6));
class P { #p(a: any = arguments.length) { return a; } r(...x: any[]) { return (this.#p as any)(...x); } q() { return this.#p(); } static #s(a: any = arguments[1]) { return a; } static s0() { return (this.#s as any)(undefined, 3); } z(a: any = arguments.length) { return a; } #o() { return { arguments }; } o() { return (this as any).#o(1, 2, 3).arguments.length; } }
t(() => new P().q()); t(() => new P().r(undefined, 2)); t(() => P.s0()); t(() => new P().z()); t(() => new P().o());
const f1 = (g: any = () => a, { a }: any) => g(); console.log(f1(undefined, { a: 1 }));
const o = { m(g: any = () => a, [a]: any) { return g(); } }; console.log(o.m(undefined, [2]));
const e = function (g: any = () => a, [a]: any) { return g(); }; console.log(e(undefined, [3]));
function s(g: any = () => b, b: any = 4) { return g(); } console.log(s());
class K2 { m(g: any = () => a, { a }: any) { return g(); } } console.log(new K2().m(undefined, { a: 5 }));
async function as(g: any = () => a, [a]: any) { await 0; return g(); } as(undefined, [6]).then((v) => console.log(v));
function* gs(g: any = () => a, [a]: any): any { yield g(); } console.log([...gs(undefined, [7])]);
