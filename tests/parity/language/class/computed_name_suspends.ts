// A computed member name that suspends is evaluated once, in source order.
export {};
let log: string[] = [];
const s = (n: string) => (log.push(n), n);
const w = async (n: string) => { log.push("<" + n); await null; log.push(n + ">"); return n; };
const show = (name: string, C: any, extra: any = "") => { console.log(name, "|", log.join(" "), "|", Object.getOwnPropertyNames(C.prototype).join(), "|", Object.getOwnPropertyNames(C).filter((x) => !["length", "name", "prototype"].includes(x)).join(), extra); log = []; };
async function decl() { class A { [await w("k")]() { return 1; } } show("decl", A); return A; }
async function decl2() { class A { [s("a")]() {} [await w("b")]() {} [s("c")]() {} } show("decl2", A); }
async function declExt() { class B { x = 1; } const h = () => (log.push("h"), B); class A extends h() { [s("a")]() {} static [await w("b")]() { return 2; } get [s("c")]() { return 3; } } const a: any = new A(); show("declExt", A, JSON.stringify([(A as any).b(), a.c, a.x])); }
async function declField() { class A { [s("a")] = 1; [await w("b")] = 2; static [await w("c")] = 3; static d = s("sd"); static { s("blk"); } [s("e")]() {} } show("declField", A, JSON.stringify([new A(), (A as any).c])); }
async function declTwice() { const cs: any[] = []; for (const i of [1, 2]) { class A { [await w("k" + i)]() { return i; } } cs.push(A); } show("declTwice", cs[1], [cs[0] === cs[1], Object.getOwnPropertyNames(cs[0].prototype).join(), new cs[0]().k1(), new cs[1]().k2()].join()); }
async function exprr() { const A = class { [await w("k")]() { return 1; } }; show("expr", A); return A; }
async function expr2() { const A = class N { [s("a")]() {} [await w("b")]() {} static [s("c")] = N; }; show("expr2", A, (A as any).c === A); }
async function exprNew() { const a = new (class { [await w("k")]() { return 1; } })(); show("exprNew", a.constructor); }
async function exprArg() { const f = (x: any, y: any) => y; show("exprArg", f(s("p"), class { [s("q")]() {} [await w("k")]() {} })); }
async function exprRet() { return class { [await w("k")]() {} [s("z")]() {} }; }
async function capt() { const v = 5; class A { [await w("k")]() { return v; } } show("capt", A, new A().k()); }
async function captLater() { let v = 5; class A { [await w("k")]() { return v; } } v = 6; show("captLater", A, (new A() as any).k()); }
async function acc() { class A { get [await w("k")]() { return 7; } set [await w("j")](x: any) {} static async [await w("m")]() { return 1; } } show("acc", A, (new A() as any).k); }
async function num() { let i = 0; class A { [(await null, i++)]() {} [(await null, i++)]() {} } show("num", A, i); }
async function objKey() { const o = { toString() { log.push("ts"); return "ok"; } }; class A { [await Promise.resolve(o) as any]() {} [s("q")]() {} } show("objKey", A); }
function* gen(): any { class A { [s("a")]() {} [yield "x"]() {} [s("b")]() {} } show("gen", A); const B = class { [yield "y"]() {} static [yield "z"] = 1; }; show("genE", B); }
async function thr() { try { class A { [s("a")]() {} [await Promise.reject("no")]() {} [s("b")]() {} } show("thr", A); } catch (e) { console.log("thr", e, log.join()); log = []; } }
async function extAwait() { class B {} class A extends (await (log.push("e"), Promise.resolve(B))) { [s("a")]() {} [await w("k")]() {} } show("extAwait", A, new A() instanceof B); }
class M { async m() { class A { [await w("k")]() { return 1; } } show("meth", A); } }
for (const f of [decl, decl2, declExt, declField, declTwice, exprr, expr2, exprNew, exprArg, capt, captLater, acc, num, objKey, thr, extAwait]) { try { await f(); } catch (e) { console.log("ERR", String(e), log.join()); log = []; } }
show("ret", await exprRet()); await new M().m(); await decl();
const g = gen(); g.next(); g.next("k1"); g.next("k2"); g.next("k3");
class T { [s("a")]() {} [await w("b")]() {} } show("top", T);
const U = class { [s("a")]() {} [await w("b")]() {} }; show("topE", U);
