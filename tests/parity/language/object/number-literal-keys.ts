export {};
// Number literals as keys: each has to get its JavaScript spelling, not its full digits.
const t = (what: string, f: () => unknown): void => { try { console.log(what, String(f())); } catch (e) { console.log(what, (e as Error).name); } };
const src: any = {}; for (const k of [1e21, 1e-7, 36028797018963970, 9223372036854775808, 1.5e300]) src[String(k)] = "v" + k;
t("pattern let", () => { const { 1e21: a, 1e-7: b, 36028797018963970: c, 1.5e300: d, ...r } = src; return [a, b, c, d, Object.keys(r)]; });
t("pattern assign", () => { let a, b, c, d; ({ 1e21: a, 1e-7: b, 36028797018963970: c, 1.5e300: d } = src); return [a, b, c, d]; });
t("pattern assign default", () => { let a, b; ({ 1e21: a = 1, 2e21: b = 2 } = src); return [a, b]; });
t("pattern param", () => (({ 1e21: a, 1e-7: b, 1.5e300: d }: any) => [a, b, d])(src));
t("pattern arrow rest", () => (({ 1e21: a, ...r }: any) => [a, Object.keys(r)])(src));
t("pattern for-of", () => { let s = ""; for (const { 1e21: a, 1e-7: b } of [src]) s += a + b; return s; });
t("pattern nested", () => { const { x: { 1e21: a } } = { x: src }; return a; });
t("pattern var", () => { var { 1e21: a, 1e-7: b } = src; return [a, b]; });
t("pattern catch", () => { try { throw src; } catch ({ 1e21: a, 1e-7: b }: any) { return [a, b]; } });
class C { 1e21() { return "m1"; } 1e-7() { return "m2"; } get 1.5e300() { return "g"; } set 2e300(v: any) { (this as any).got = v; } static 3e21() { return "s"; } static get 4e21() { return "sg"; } 5e21 = "f"; static 6e21 = "sf"; 36028797018963970() { return "m3"; } }
const c: any = new C(); const k = (s: string): number => Number(s);
t("class methods", () => [c[k("1e21")]?.(), c[k("1e-7")]?.(), c[1e21]?.(), c[1e-7]?.(), c[36028797018963970]?.()]);
t("class accessors", () => { c[k("2e300")] = 9; return [c[k("1.5e300")], c[1.5e300], c.got]; });
t("class static", () => [(C as any)[k("3e21")]?.(), (C as any)[k("4e21")], (C as any)[k("6e21")], c[k("5e21")]]);
t("class names", () => [Object.getOwnPropertyNames(C.prototype), Object.getOwnPropertyNames(C).filter((x) => /\d/.test(x)), Object.keys(c)]);
t("method name", () => [c["1e+21"]?.name, c["36028797018963970"]?.name, (C as any)["3e+21"]?.name]);
class P { 36028797018963970() { return "p1"; } 1e21() { return "p2"; } 9223372036854775808() { return "p3"; } }
class D extends P { a() { return super[36028797018963970](); } b() { return super[1e21](); } c() { return super[9223372036854775808](); } d() { return typeof super[36028797018963970]; } }
t("super", () => { const d = new D(); const r: any[] = []; for (const m of ["a", "b", "c", "d"] as const) { try { r.push(d[m]()); } catch (e) { r.push((e as Error).name); } } return r; });
const obj: any = { 1e21() { return 1; }, get 1e-7() { return 2; }, set 2e21(v: any) { this.z = v; }, 36028797018963970() { return 3; }, 1.5e300: 4 };
t("object literal", () => [obj["1e+21"]?.(), obj["1e-7"], obj["36028797018963970"]?.(), obj["1.5e+300"], Object.keys(obj), obj["1e+21"]?.name]);
t("write any", () => { const o: any = {}; o[1e21] = 1; o[1e-7] = 2; o[36028797018963970] = 3; o[-36028797018963970] = 4; o[9223372036854775807] = 5; o[-9223372036854775808] = 6; o[-0] = 7; return Object.keys(o); });
t("write update", () => { const o: any = {}; o[36028797018963970] = 1; o[36028797018963970]++; o[36028797018963970] += 2; o[72057594037927940] ??= 3; o[72057594037927940] &&= 4; return [Object.keys(o), o["36028797018963970"], o["72057594037927940"]]; });
t("write typed", () => { const o: { [x: number]: number } = {}; o[36028797018963970] = 1; const p: Record<number, number> = { 36028797018963970: 5 }; p[36028797018963970] = 2; return [Object.keys(o), Object.keys(p), o["36028797018963970" as any]]; });
t("write class", () => { class E { [x: number]: number } const e = new E(); e[36028797018963970] = 1; return Object.keys(e); });
t("write this", () => { class E { [x: number]: number; constructor() { this[36028797018963970] = 1; } } return Object.keys(new E()); });
t("write function", () => { const f: any = () => 1; f[36028797018963970] = 1; return Object.keys(f); });
t("write array", () => { const a: any[] = []; a[36028797018963970] = 1; a[1e21] = 2; return [Object.keys(a), a[36028797018963970], a[1e21], a.length]; });
t("write setter", () => { let got; const o: any = { set 36028797018963970(v: any) { got = v; } }; o[36028797018963970] = 8; return got; });
t("Reflect", () => { const o: any = {}; Reflect.set(o, 36028797018963970, 1); Object.defineProperty(o, 72057594037927940, { value: 2, enumerable: true }); return [Object.keys(o), Reflect.get(o, 36028797018963970), Reflect.has(o, 72057594037927940), Reflect.deleteProperty(o, 36028797018963970), Object.keys(o)]; });
t("read", () => [src[36028797018963970], src[1e21], src[1e-7], src?.[1e21], 1e21 in src, Object.hasOwn(src, 1e21), delete src[1e21], 1e21 in src]);
