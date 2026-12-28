// `bind`, `call` and `apply` of a Proxy over a function, a bound function and a class.
const show = (l: string, f: () => any) => { try { console.log(l, JSON.stringify(f())); } catch (e: any) { console.log(l, e.constructor.name); } };
const o = { n: "o" };
function fn(this: any, ...a: any[]) { return [this?.n, ...a]; }
class K { a: any; constructor(...a: any[]) { this.a = a; } static st(...a: any[]) { return ["st", ...a]; } }
const bound = fn.bind({ n: "B" }, "b0");
const targets: [string, any][] = [["fn", fn], ["bound", bound], ["K", K], ["method", { m(...a: any[]) { return a; } }.m]];
const x = 1;
const handlers: [string, any][] = [["none", {}], ["apply", { apply(t: any, th: any, args: any[]) { return ["trap", th?.n, args]; } }],
  ["get", { get(t: any, k: any, r: any) { return k === "call" || k === "bind" || k === "apply" ? Reflect.get(t, k) : Reflect.get(t, k, r); } }],
  ["construct", { construct(t: any, a: any[]) { return { c: a }; } }]];
for (const [tn, t] of targets) for (const [hn, h] of handlers) {
  const p: any = new Proxy(t, h); const l = tn + "/" + hn;
  show(l + " call", () => p(1, 2)); show(l + " .call", () => p.call(o, 1, 2)); show(l + " .apply", () => p.apply(o, [1, 2]));
  show(l + " .bind", () => p.bind(o, x)(2)); show(l + " .bind...", () => p.bind(o, ...[x])(2)); show(l + " bindfn", () => typeof p.bind(o));
  show(l + " .call...", () => p.call(o, ...[x, 3]));
  show(l + " FPcall", () => Function.prototype.call.call(p, o, 5)); show(l + " FPbind", () => Function.prototype.bind.call(p, o, 5)(6));
  show(l + " Rapply", () => Reflect.apply(p, o, [7])); show(l + " bindmeta", () => { const b = p.bind(o, 1); return [b.name, b.length, Object.hasOwn(b, "prototype")]; });
  if (tn === "K") { show(l + " new", () => new p(1)); show(l + " newbind", () => new (p.bind(o, 1))(2)); }
  show(l + " bindbind", () => p.bind(o, 1).bind({ n: "z" }, 2)(3));
  const m = p.bind; show(l + " extracted", () => m.call(p, o, 8)(9)); show(l + " elem", () => p["bind"](o, 1)(2)); show(l+" unbound", () => p.bind()(4));
}
const pp: any = new Proxy(new Proxy(fn, {}), {}); show("nested", () => pp.bind(o, 1)(2));
const own: any = new Proxy(Object.assign(function () { }, { bind: (...a: any[]) => ["ownbind", ...a] }), {}); show("ownbind", () => own.bind(1, 2));
const trapb: any = new Proxy(fn, { get(t, k) { return k === "bind" ? (...a: any[]) => ["tb", ...a] : (t as any)[k]; } }); show("trapbind", () => [trapb.bind(1, 2), trapb.bind(...[1, 2])]);
const objp: any = new Proxy({} as any, {}); show("objbind", () => objp.bind(1)); show("objcall", () => objp.call(1));
const rv: any = Proxy.revocable(fn, {}); const rb = (rv.proxy as any).bind(o, 1); rv.revoke(); show("revoked", () => rb(2)); show("revoked2", () => rv.proxy.bind(o));
show("methodproxy", () => { const q = { n: "q", f: new Proxy(fn, {}) as any }; return [q.f(1), q.f.bind(q, 2)(3)]; });
const kp: any = new Proxy(K, {}); show("st", () => [kp.st(1), kp.st.bind(o, 1)(2)]);
