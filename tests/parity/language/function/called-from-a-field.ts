// Functions of every kind called from a field, empty literals that grow, and what a timer refuses.
class Box { f: any; g: any; h?: any; n = 3; constructor(o: any = {}) { this.f = o.f; this.g = o.g ?? (() => 1); this.h = o.h; } run(x: any) { return [this.f(x), this.g(x), this.h?.(x)]; } }
const o = { n: 9, m(x: any) { return this.n + x; }, get g() { return this.n; } };
const t = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, e.name, e.message); } };
t("method", () => new Box({ f: o.m }).run(1)); t("bound", () => new Box({ f: o.m.bind(o) }).run(1)); t("arrow", () => new Box({ f: (x: any) => x * 2, h: o.m }).run(1));
t("fn", () => new Box({ f: function (this: any, x: any) { return this.n * x; } }).run(5)); t("proxy", () => new Box({ f: new Proxy(o.m, {}) }).run(1)); t("none", () => new Box({}).run(1)); t("str", () => new Box({ f: "s" }).run(1)); t("class", () => new Box({ f: Box }).run(1)); t("builtin", () => new Box({ f: Math.abs, h: String }).run(-4));
const lit = (i: number) => { const e: any = {}; if (i & 1) e.a = i; if (i & 2) e["b" + (i & 3)] = [i]; if (i & 4) e[i] = 1; return e; };
let s = ""; for (let i = 0; i < 4000; i++) { const e = lit(i); if (i % 500 < 8) s += JSON.stringify(e) + Object.keys(e).length; } console.log(s);
const { a = 1, b: { c = 2 } = {} as any, ...rest } = {} as any; console.log(a, c, rest, Object.getPrototypeOf({}) === Object.prototype);
for (const v of [undefined, null, 5, "x", {}, Symbol("q"), new Proxy({}, {})] as any[]) t("timer", () => setTimeout(v, 0)); setTimeout(new Proxy(() => console.log("px"), {}), 0); setTimeout(o.m, 0, 1); setImmediate((x: any) => console.log("imm", x), 7); queueMicrotask(() => console.log("mt"));
