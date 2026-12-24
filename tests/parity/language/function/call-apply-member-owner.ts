// `o.call(..)` / `o.apply(..)` reads the member from `o` first (ECMA-262
// 13.3.6.1, 10.1.8.1): `Function.prototype.call` / `.apply` runs only when that
// is the value read. `Reflect.apply` and every own or inherited member named
// `call` / `apply` is called itself, with `o` as `this`.
const log: string[] = [];
function fn(this: any, ...a: any[]): string {
  return a.length + ":" + a.join(",") + ":" + (this === undefined ? "undefined" : this === null ? "null" : typeof this);
}
function t(name: string, run: () => unknown): void {
  log.length = 0;
  let out: string;
  try {
    out = String(run());
  } catch (e) {
    out = "threw " + (e as Error).name;
  }
  console.log(name, out, log.join(" "));
}
function ev<T>(tag: string, v: T): T {
  log.push(tag);
  return v;
}

// Reflect: `apply` is its own function, `call` is absent.
const R = Reflect as unknown as { apply: any; call: any };
const box: any = { r: Reflect };
const list = [1, 2, 3];
t("R.apply", () => R.apply(fn, null, [1, 2, 3]));
t("R.apply list", () => R.apply(fn, null, list));
t("R.apply like", () => R.apply(fn, null, { length: 2, 0: "a", 1: "b" }));
t("R[apply]", () => R["apply"](fn, 7, list));
t("R.apply?.", () => R.apply?.(fn, null, list));
t("R?.apply", () => R?.apply(fn, null, list));
t("box.r.apply", () => box.r.apply(fn, null, list));
t("R.apply spread", () => R.apply(...([fn, null, list] as [any, any, any])));
t("R.apply 0", () => R.apply());
t("R.apply 1", () => R.apply(fn));
t("R.apply 2", () => R.apply(fn, null));
t("R.apply 4", () => R.apply(fn, null, list, 9));
t("R.apply order", () => R.apply(ev("f", fn), ev("this", {}), ev("list", list)));
t("R.apply on class", () => R.apply(class {}, null, list));
t("R.call", () => R.call(fn, null, 1));
t("Reflect.apply", () => Reflect.apply(fn, null, list));
t("R.apply.call", () => R.apply.call(null, fn, null, list));
t("R.apply.apply", () => R.apply.apply(null, [fn, null, list]));

// The other namespace objects have neither member.
const M: any = Math;
const J: any = JSON;
t("Math.call", () => M.call(null, 1));
t("JSON.apply", () => J.apply(null, [1]));

// Constructors and builtin functions inherit both from Function.prototype.
const A: any = Array;
const St: any = String;
const max: any = Math.max;
t("Array.call", () => A.call(null, 1, 2, 3).join("|"));
t("Array.apply", () => A.apply(null, list).join("|"));
t("Array.apply nullish", () => A.apply(null, null).length);
t("String.call", () => St.call(null, 12) + "!");
t("String.apply", () => St.apply(null, [34]) + "!");
t("max.call", () => max.call(null, 1, 5, 2));
t("max.apply", () => max.apply(null, [1, 5, 2]));
t("Error.call", () => (Error as any).call(null, "m").message);
t("TypeError.apply", () => (TypeError as any).apply(null, ["m"]).message);

// Object literals: own members, a getter, an inherited one.
const lit: any = {
  id: "lit",
  call(this: any, ...a: any[]) { return this.id + ".call " + a.join(","); },
  apply(this: any, ...a: any[]) { return this.id + ".apply " + a.length; },
};
t("lit.call", () => lit.call(1, 2));
t("lit.apply", () => lit.apply(1, [2, 3], 4));
t("lit.call 0", () => lit.call());
t("lit.apply order", () => lit.apply(ev("a", 1), ev("b", 2)));
const heir: any = Object.create(lit, { id: { value: "heir" } });
t("heir.call", () => heir.call(3));
t("heir.apply", () => heir.apply(null, list));
const got: any = {
  id: "got",
  get apply() { log.push("get"); return function (this: any, ...a: any[]) { return this.id + a.length; }; },
};
t("getter", () => got.apply(ev("a", 1), ev("b", 2)));
t("no member", () => ({} as any).apply(null, list));
t("not callable", () => ({ call: 5 } as any).call(null));
t("undefined member", () => ({ apply: undefined } as any).apply(null, list));
const bare: any = Object.create(null);
t("null proto absent", () => bare.call(1));
bare.call = function (this: any, x: number) { return (this === bare) + " " + x; };
bare.apply = Reflect.apply;
t("null proto own", () => bare.call(1));
t("borrowed Reflect.apply", () => bare.apply(fn, null, list));

// Classes: instance methods, statics, an inherited static, plain ones.
class K {
  id = "K#";
  call(x: number): string { return this.id + "call" + x; }
  apply(x: any, y: any): string { return this.id + "apply" + y.length; }
}
class K2 extends K {
  id = "K2#";
  apply(x: any, y: any): string { return "sub " + super.apply(x, y); }
}
const k: any = new K();
const k2: any = new K2();
t("inst.call", () => k.call(1));
t("inst.apply", () => k.apply(1, list));
t("sub inst.call", () => k2.call(1));
t("sub inst.apply", () => k2.apply(1, list));
class S {
  static id = "S";
  static call(x: number): string { return this.id + ".call" + x; }
  static apply(x: any, y: any): string { return this.id + ".apply" + y.length; }
}
class S2 extends S { static id = "S2"; }
class P {}
t("static call", () => (S as any).call(1));
t("static apply", () => (S as any).apply(1, list));
t("inherited static call", () => (S2 as any).call(1));
t("inherited static apply", () => (S2 as any).apply(1, list));
t("class call", () => (P as any).call(1));
t("class apply", () => (P as any).apply(1, list));

// Functions: inherited, own, a mix at one site.
const own: any = function () { return "body"; };
own.call = function (this: any, x: number) { return (this === own) + " own call " + x; };
own.apply = (x: any, y: any) => "own apply " + y.length;
t("fn.call", () => fn.call(1, 2, 3));
t("fn.apply", () => fn.apply(1, [2, 3] as any));
t("fn.call 0", () => (fn as any).call());
t("fn.apply 0", () => (fn as any).apply());
t("fn.apply bad list", () => (fn as any).apply(null, 5));
t("own.call", () => own.call(1));
t("own.apply", () => own.apply(1, list));
t("bound.call", () => fn.bind(1 as any, 8).call(null, 9));
const mixed: any[] = [fn, own, lit, Reflect, max, k, S];
for (let i = 0; i < mixed.length; i++) t("mixed " + i, () => mixed[i].apply(fn, list, list));

// Proxy: the get trap is asked for the member, once.
const px: any = new Proxy(fn as any, {
  get(o: any, key: any) { log.push("get " + String(key)); return o[key]; },
});
t("proxy.call", () => px.call(null, 1));
t("proxy.apply", () => px.apply(null, list));
const pr: any = new Proxy(Reflect as any, {});
t("proxy of Reflect", () => pr.apply(fn, null, list));

// A nullish receiver throws before any call.
t("undefined.call", () => (undefined as any).call(null));
t("null.apply", () => (null as any).apply(null, list));
t("number.call", () => (5 as any).call(null));
