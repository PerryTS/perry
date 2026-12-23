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

// No store in this program reaches a `call` or `apply` member, so the facts
// prove which one each site reads; the stores are in
// test_gap_call_apply_member_owner.ts.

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

// Program, bound and builtin functions inherit both.
t("fn.call", () => fn.call(1, 2, 3));
t("fn.apply", () => fn.apply(1, [2, 3] as any));
t("fn.call 0", () => (fn as any).call());
t("fn.apply 0", () => (fn as any).apply());
t("bound.call", () => fn.bind(1 as any, 8).call(null, 9));
t("hasOwn.call", () => Object.prototype.hasOwnProperty.call({ a: 1 }, "a"));
