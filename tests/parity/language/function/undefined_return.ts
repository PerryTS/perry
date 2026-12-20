// A TypeScript return annotation proves nothing about the value a call yields: a
// body may complete without a `return` (undefined) or return any value. The
// arithmetic of the call site applies ToNumeric to what arrives.
import { xn, xs, st, ar, K } from "./fixtures/undefined_return_mod.ts";
{ // every callee kind
function f(k: any): number { if (k === "a") return 1; }
console.log(f("b") * 2, f("b") + 1, f("b") === undefined, typeof f("b"));
const g = (k: any): number => { if (k === "a") return 1; };
console.log(g("b") * 2, g("b") - 1, -g("b"), g("b") | 0, typeof g("b"));
class C { m(k: any): number { if (k === "a") return 1; } get p(): number { if (this === null) return 1; } static s(k: any): number { if (k === "a") return 1; } }
const c = new C();
console.log(c.m("b") * 2, c.p * 2, C.s("b") * 2, typeof c.m("b"), typeof c.p);
function s(k: any): string { if (k === "a") return "x"; }
console.log(s("b") + "y", s("b") === undefined, typeof s("b"), `${s("b")}`);
function b(k: any): boolean { if (k === "a") return true; }
console.log(b("b"), b("b") ? 1 : 2, b("b") === false, b("b") === undefined, typeof b("b"), !b("b"));
function bi(k: any): bigint { if (k === "a") return 1n; }
console.log(bi("b"), typeof bi("b"));
try { console.log(bi("b") * 2n); } catch (e) { console.log((e as Error).name); }
const h: (k: any) => number = [f, g][Math.random() < 2 ? 0 : 1];
console.log(h("b") * 2, typeof h("b"));
async function as(k: any): Promise<number> { if (k === "a") return 1; }
function* ge(k: any): Generator<number, number> { if (k === "a") return 1; }
console.log((ge("b").next().value as number) * 2);
}
{ // every statement that can end a body
function t(f: () => any): any { try { return f(); } catch (e) { return (e as Error).name; } }
function w(n: any): number { while (n > 0) { if (n === 5) return 1; n--; } }
function sw(k: any): number { switch (k) { case "a": return 1; case "b": break; default: } }
function tr(k: any): number { try { if (k === "a") return 1; } finally { if (k === "q") return 2; } }
function ca(k: any): number { try { if (k === "b") throw 1; return 3; } catch { } }
function la(k: any): number { a: { if (k === "b") break a; return 1; } }
function em(): number { }
function br(): number { return; }
function nest(k: any): number { if (k) { if (k === "a") { return 1; } else if (k === "c") { return 2; } } else { return 3; } }
function inf(k: any) { if (k === "a") return 1; }
function infb(k: any) { if (k === "a") return 1; return; }
function rec(n: number): number { if (n > 0) return rec(n - 1); }
function fo(k: any[]): number { for (const x of k) if (x === "a") return 1; }
function dw(k: any): number { do { if (k === "a") return 1; } while (false); }
function fib(n: number): number { if (n < 2) return n; return fib(n - 1) + fib(n - 2); }
const all: [string, () => number][] = [["w", () => w(3)], ["sw", () => sw("b")], ["tr", () => tr("b")], ["ca", () => ca("b")], ["la", () => la("b")], ["em", em], ["br", br], ["nest", () => nest("b")], ["inf", () => inf("b")!], ["infb", () => infb("b")!], ["rec", () => rec(3)], ["fo", () => fo([])], ["dw", () => dw("b")]];
for (const [n, f] of all) console.log(n, f() * 2, f() + 1, f() === undefined, typeof f());
console.log(w(3) * 2, sw("b") * 2, tr("b") * 2, ca("b") * 2, la("b") * 2, em() * 2, br() * 2, nest("b") * 2, inf("b")! * 2, infb("b")! * 2, rec(3) * 2, fo([]) * 2, dw("b") * 2);
console.log(w(3) + 1, sw("b") - 1, -tr("b"), ca("b") | 0, la("b") ? 1 : 2, em() < 1, br() === undefined, nest("b") == null, typeof inf("b"), infb("b") ?? 5, rec(3) || 6, !fo([]), `${dw("b")}`);
console.log(w(5) * 2, sw("a") * 2, tr("a") * 2, ca("a") * 2, la("a") * 2, nest("a") * 2, inf("a")! * 2, fo(["a"]) * 2, dw("a") * 2, fib(15));
let acc = 0; for (let i = 0; i < 3; i++) acc += sw(i === 2 ? "b" : "a"); console.log(acc);
const x = sw("b"); console.log(x * 2, x + 1, typeof x, x === undefined); let y: number = 4; y = sw("b"); console.log(y * 2, y);
const ar: number[] = [sw("b"), sw("a")]; ar.push(sw("b")); console.log(ar, ar[0] * 2, ar[2] + 1);
const ta = new Float64Array(2); ta[0] = sw("b"); ta[1] = sw("a"); console.log(ta); const i8 = new Uint8Array(1); i8[0] = sw("b"); console.log(i8);
const ob = { n: sw("b") }; console.log(ob, ob.n * 2, Math.floor(sw("b")), Math.max(1, sw("b")), Number.isNaN(sw("b")), isNaN(sw("b")), JSON.stringify({ a: sw("b") }));
console.log([1, 2, 3][sw("b")], "abc".charAt(sw("b")), sw("b") ** 2, sw("b") % 2, ~sw("b"), sw("b") >>> 0, sw("b") <= 0, sw("b") == sw("b"), t(() => (sw("b") as any).foo));
}
{ // the product is a proven Number: the factor undefined must be converted first
class Scale { f: number; constructor() { this.f = 2; } }
const scale = new Scale();
function sel(k: any): number { switch (k) { case "a": return 3; case "b": break; } }
function scaled(k: any): number { return scale.f * sel(k); }
console.log(scaled("a"), scaled("b"), scaled("c") + 1); scale.f = 1.5; console.log(scaled("a"), scaled("b"));
}
{ // a returned value of another type
function pad(k: any): void { for (let i = 0; i < 3; i++) if (k === i) console.log("pad"); }
const box: any[] = ["7", undefined, null, { valueOf() { return 4; } }, 5n, true];
function num(i: any): number { pad("z"); for (let j = 0; j < 1; j++) if (i > 90) return 1; return box[i]; }
console.log(num(0) * 2, num(0) + 1, num(0) - 1, typeof num(0), num(0) === (7 as any), -num(0), num(0) | 0, num(0) < 8);
console.log(num(1) * 2, num(1) + 1, num(1) === undefined, num(1) ? "t" : "f", num(1) < 3, Math.max(num(1), 1));
console.log(num(2) * 2, num(2) + 1, num(2) === null, num(2) ? "t" : "f");
console.log(num(3) * 2, num(3) + 1, typeof num(3));
console.log(num(5) * 2, num(5) + 1, typeof num(5), num(5) === (true as any));
try { console.log(num(4) * 2); } catch (e) { console.log((e as Error).name); }
try { console.log((num(4) as any) * (num(4) as any), num(4) + num(4)); } catch (e) { console.log((e as Error).name); }
console.log(`${num(0)}|${num(1)}|${num(2)}`, num(0) + num(1), [num(0), num(1)], String(num(1)));
let acc = 0; for (let i = 0; i < 3; i++) acc += num(0); console.log(acc);
const v = num(0); console.log(v * 2, v + 1, typeof v);
const arr: number[] = []; arr.push(num(0)); arr.push(num(1)); arr[2] = num(2); console.log(arr, arr[0] + 1);
}
{ // string, boolean, bigint, array
function pad(k: any): void { for (let i = 0; i < 3; i++) if (k === i) console.log("pad"); }
const box: any[] = [7, undefined, null, { toString() { return "o"; } }, 5n, true, "s"];
function str(i: any): string { pad("z"); for (let j = 0; j < 1; j++) if (i > 90) return "q"; return box[i]; }
console.log(str(0) + "y", (str(0) as any) + 1, typeof str(0), str(0) === (7 as any), str(1) + "y", str(1) === undefined, str(2) === null);
console.log(str(1) ? "t" : "f", str(0) < "8", str(6) + str(0), str(0) + str(0), `${str(1)}`, str(3) + "z", [str(0)]);
try { console.log(str(1).length); } catch (e) { console.log((e as Error).name); }
console.log(str(0).length, (str(0) as any).toFixed(1));
const v = str(0); console.log(v + "a", v + v, typeof v);
function boo(i: any): boolean { pad("z"); for (let j = 0; j < 1; j++) if (i > 90) return true; return box[i]; }
console.log(boo(0), boo(1), boo(1) === false, boo(0) ? 1 : 2, boo(1) ? 1 : 2, !boo(1), !boo(0), boo(0) === true, typeof boo(0), (boo(0) as any) + 1, boo(6) && 3, boo(1) || 4);
function big(i: any): bigint { pad("z"); for (let j = 0; j < 1; j++) if (i > 90) return 1n; return box[i]; }
try { console.log(big(0) + (1 as any), (big(0) as any) * 2, big(0) === (7 as any), typeof big(0)); } catch (e) { console.log((e as Error).name); }
try { console.log(big(1) * 2n); } catch (e) { console.log((e as Error).name); }
try { console.log(big(0) * 2n); } catch (e) { console.log((e as Error).name); }
function arrf(i: any): number[] { pad("z"); for (let j = 0; j < 1; j++) if (i > 90) return [1]; return box[i]; }
try { console.log(arrf(1)[0]); } catch (e) { console.log((e as Error).name); }
console.log(arrf(6).length, arrf(6)[0], (arrf(6) as any) + 1);
}
{ // another module
console.log(xn("b") * 2, xn("b") + 1, xn("b") === undefined, typeof xn("b"), xs(0) * 2, xs(0) + 1, typeof xs(0), xs(1) - 1);
console.log(st(1) + "y", st(1) === undefined, typeof st(1), st(0) + st(1), ar("b") * 2, typeof ar("b"), ar("b") + 1);
const k = new K();
console.log(K.s("b") * 2, K.s("b") + 1, typeof K.s("b"), k.m(0) * 2, k.m(0) + 1, k.m(1) * 2, K.t("b") + "y", typeof K.t("b"), k.g * 2, k.g + 1);
const fs = [xn, ar, xs]; for (const f of fs) console.log(f("b") * 2, typeof f("b"));
console.log(xn("b") ? 1 : 2, xn("b") < 2, xn("b") | 0, -xn("b"), ~xn("b"), xn("b") ** 2, xn("b") % 2, Math.abs(xn("b")), xn("b")?.toString());
class D extends K { m(i: any): number { return super.m(i) + 1; } q(i: any): number { return super.m(i) * 2; } }
console.log(new D().m(0), new D().q(1), new D().q(0));
}
{ // parameters, fields, locals, elements
const box: any[] = ["7", undefined, null, 6n, 3n, 1.5, true];
function pad(k: any): void { for (let i = 0; i < 3; i++) if (k === i) console.log("pad"); }
function t(f: () => any): any { try { return f(); } catch (e) { return (e as Error).name; } }
function band(a: any, b: any): number { return a & b; }
function bnot(a: any): number { pad("z"); return ~a; }
console.log(t(() => band(box[3], box[4])), t(() => (band(box[3], box[4]) as any) + 1n), t(() => band(box[3], box[4]) * 2), typeof band(box[3], box[4]), t(() => bnot(box[3]) * 2), typeof bnot(box[3]));
{ let h: number = 0; h = band(box[3], box[4]); console.log(h, typeof h); }
function clamp(v: number, lo: number, hi: number): number { if (v < lo) return lo; if (v > hi) return hi; return v; }
console.log(clamp(box[0], 1, 9), typeof clamp(box[0], 1, 9), clamp(box[0], 1, 9) + 1, clamp(box[1], 1, 9) * 2, clamp(box[0], box[4], 9));
function id(x: number): number { return x; }
console.log(id(box[0]) + 1, id(box[1]) * 2, typeof id(box[3]));
function add(a: number, b: number): number { return a + b; }
console.log(add(box[0], 1), add(box[0], 1) * 2, add(box[1], 1), t(() => add(box[3], box[4])), typeof add(box[3], box[4]));
function p(x: number, y: string, z: boolean): void { pad("z"); for (let i = 0; i < 2; i++) console.log(x * 2, x + 1, typeof x, x === undefined, y + "q", typeof y, z ? 1 : 2, typeof z, !z); }
p(box[0], box[5], box[0]); p(box[1], box[1], box[1]); t(() => p(box[6], box[2], box[2]));
class F { n: number; s: string; b: boolean; q: number = box[0]; constructor(i: any) { this.n = box[i]; this.s = box[i]; this.b = box[i]; } sum(): number { let a = 0; for (let i = 0; i < 2; i++) a += this.n; return a; } }
for (const i of [0, 1, 2, 5, 6]) { const o = new F(i); console.log(o.n * 2, o.n + 1, typeof o.n, o.s + "y", typeof o.s, o.b ? 1 : 2, o.q + 1, o.q * 2, o.sum()); }
for (let i = 0; i < 3; i++) { let l: number = box[i]; const c: number = box[i]; let w: number; if (i > 5) w = 1; console.log(l * 2, l + 1, typeof l, c * 2, c + 1, w! * 2, w! === undefined); l += 1; console.log(l); }
const na: number[] = [box[0], box[1], 3]; let sum = 0; for (let i = 0; i < na.length + 1; i++) sum += na[i]; console.log(sum, na[1] * 2, na[0] + 1, na[9] * 2);
const cb = [1, 2].map((x): number => box[x]); console.log(cb, cb[0] * 2, cb[1] + 1);
const rec: { n: number } = { n: box[0] }; console.log(rec.n + 1, rec.n * 2);
const js: { n: number; s: string } = JSON.parse('{"n":"7"}'); console.log(js.n + 1, js.n * 2, js.s + "z", typeof js.n);
console.log([3, 1, 2].sort((a, b): number => { if (a > b) return 1; if (a < b) return -1; }).join());
}
{ // integer returns
const box: any[] = ["7", undefined, null, 6n, 3n, 1.5, true];
function t(f: () => any): any { try { return f(); } catch (e) { return (e as Error).name; } }
function band(a: number, b: number): number { for (let i = 0; i < 1; i++) if (a === 99) return 1; return a & b; }
function shl(a: any, b: any): number { if (a === 99) return 1; return a << b; }
function hash(h: number, c: number): number { return ((h << 5) - h + c) | 0; }
function loop(x: any, y: any): any { let h: number = 1; let s = 0; for (let i = 0; i < 3; i++) { h = band(x, y); s = s + 1; } return [typeof h, h, s]; }
function loop2(x: any, y: any): any { let h = shl(x, y); const k = h; return [typeof k, k, t(() => (k as any) * 2), t(() => (k as any) * 2n)]; }
function loop3(x: any): any { let h = 0; for (let i = 0; i < 3; i++) h = hash(h, x); return h; }
function loop5(x: any, y: any): any { let h: number = 0; for (let i = 0; i < 3; i++) h = x & y; return [typeof h, h]; }
console.log(loop(box[3], box[4]), loop(6, 3), loop(box[0], 5), t(() => loop(box[3], 5)));
console.log(loop2(box[3], box[4]), loop2(3, 2), loop2(box[0], 1));
console.log(loop3(box[0]), loop3(3), t(() => loop3(box[3])));
console.log(loop5(box[3], box[4]), loop5(6, 3));
}
async function as(k: any): Promise<number> { if (k === "a") return 1; }
as("b").then((v) => console.log(v * 2, v + 1, typeof v));
