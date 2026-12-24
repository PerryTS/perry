// A let, const or class whose case was skipped is in its dead zone in the
// cases that run, also for the classes and functions declared there.
const t = (name: string, f: (n: number) => any) => { const r: string[] = []; for (let n = 0; n <= 3; n++) { try { r.push(JSON.stringify(f(n)) ?? "undefined"); } catch (e) { r.push((e as Error).name + " " + (e as Error).message); } } console.log(name, "|", r.join(" / ")); };
t("let of a skipped case in a method", (n) => { switch (n) { case 0: let x = "x" + n; case 1: class D { m() { return x; } } return new D().m(); default: return n; } });
t("let of a skipped case in a function", (n) => { switch (n) { case 0: let x = "x" + n; case 1: function g() { return x; } return g(); default: return n; } });
t("let of a skipped case in a class in a function", (n) => { switch (n) { case 0: let x = "x" + n; case 1: { const g = () => { class D { m() { return x; } } return new D().m(); }; return g(); } default: return n; } });
t("let of a skipped case in a constructor", (n) => { switch (n) { case 0: let x = "x" + n; case 1: class D { v; constructor() { this.v = x; } } return new D().v; default: return n; } });
t("let of a skipped case in a field", (n) => { switch (n) { case 0: const x = "x" + n; case 1: class D { v = x; } return new D().v; default: return n; } });
t("let of a skipped case written later", (n) => { switch (n) { case 0: let x = "x" + n; case 1: class D { m() { x = "w"; return x; } } return new D().m(); default: return n; } });
t("typeof", (n) => { switch (n) { case 0: let x = "x" + n; case 1: class D { m() { return typeof x; } } return new D().m(); default: return n; } });
t("class of an earlier case", (n) => { switch (n) { case 0: class C { v = n; } case 1: return new C().v; default: return typeof C; } });
t("class of a skipped case in a closure", (n) => { switch (n) { case 0: class C { v() { return n; } } case 1: { const g = () => new C().v(); return g(); } default: return n; } });
t("class of a skipped case in a method", (n) => { switch (n) { case 0: class C { static v = "s" + n; } case 1: class D { m() { return C.v; } } return new D().m(); default: class E extends C {} return E.v; } });
t("class of a skipped case in a function", (n) => { switch (n) { case 0: class C { m() { return x; } } case 1: function g() { return new C().m(); } let x = n * 2; return g(); default: return (() => g())(); } });
t("class expression keeps its name", (n) => { switch (n) { case 0: case 1: const K = class C { me() { return C === K; } }; return new K().me(); default: return typeof (globalThis as any).C; } });
t("fall through", (n) => { const r: any[] = []; switch (n) { case 0: r.push("a"); class C { x = n; } case 1: r.push("b"); case 2: try { r.push(new C().x); } catch (e) { r.push((e as Error).name); } } return r; });
t("in a loop", (n) => { const r: any[] = []; for (let i = 0; i < 3; i++) switch ((i + n) % 2) { case 0: class C { x = i; } r.push(C); break; case 1: try { r.push(C); } catch (e) { r.push(null); } } return r.map((C) => C && new C().x); });
t("class test expression", (n) => { switch (n) { case 0: class C {} return 0; case (typeof n as any) === "x" ? C : 1: return "one"; default: return "other"; } });
export {};
