// Closures made while a class is defined (static fields and blocks, computed
// keys) read the bindings that change after the class was evaluated.
const t = (name: string, f: (n: number) => any) => { const r: string[] = []; for (let n = 1; n <= 3; n++) { try { r.push(JSON.stringify(f(n)) ?? "undefined"); } catch (e) { r.push(String(e)); } } console.log(name, "|", r.join(" / ")); };
t("static field closure, later let", (n) => { let read: any; class H { static seed = (read = () => x, 1); m() { return x; } } let x = n; x++; return [read(), new H().m()]; });
t("static field closure only", (n) => { let read: any; class H { static seed = (read = () => x, 1); } let x = n; x++; return read(); });
t("static block closure", (n) => { let read: any; class H { static { read = () => x; } m() { return x; } } let x = n; x++; return [read(), new H().m()]; });
t("static block closure only", (n) => { let read: any; class H { static { read = () => x; } } let x = n; x++; return read(); });
t("static field, written", (n) => { let x = n; let w: any; class H { static seed = (w = () => ++x, x); m() { return x; } } w(); return [H.seed, x, new H().m()]; });
t("static field reads early", (n) => { try { class H { static seed = x; m() { return x; } } return new H().m(); } catch (e) { return (e as Error).message; } let x = n; });
t("static private", (n) => { let read: any; class H { static #p = (read = () => x, 7); static p() { return H.#p; } m() { return x; } } let x = n; return [read(), H.p(), new H().m()]; });
t("static arrow field", (n) => { class H { static get2 = () => x; m() { return x; } } let x = n; x *= 2; return [H.get2(), new H().m()]; });
t("static arrow this", (n) => { class H { static me = () => [this === undefined, x]; static self = () => H; m() { return x; } } let x = n; return [H.me(), H.self() === H]; });
t("static names later class", (n) => { class H { static make = () => new L(); m() { return L; } } class L { v = n; } return [H.make().v, H.make() instanceof L, new H().m() === L]; });
t("expression static", (n) => { const H = class { static make = () => new L(); m() { return [L, x]; } }; class L { v = n; } let x = n; return [H.make().v, H.make() instanceof L, new H().m()[1]]; });
t("computed key closure", (n) => { let read: any; class H { [(read = () => x, "k")]() { return x; } } let x = n; x++; return [read(), (new H() as any).k()]; });
t("static computed", (n) => { class H { static ["a" + n] = () => x; m() { return x; } } let x = n; return [(H as any)["a" + n](), new H().m()]; });
t("in a loop", (n) => { const r: any[] = []; for (let i = 0; i < 2; i++) { class H { static g = () => [x, i]; m() { return x; } } let x = [n, i]; r.push(H); } return r.map((H) => [H.g(), new H().m()]); });
t("static names a later class with a parent", () => { let read: any; class Holder { static seed = (read = () => C, 1); value() { return C; } } class C extends Error {} return [read() === C, new Holder().value() === C]; });
export {};
