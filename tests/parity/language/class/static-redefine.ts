// Object.defineProperty over an existing static turns an accessor into a data
// property and back (ECMA-262 10.1.6.3 step 6): the attributes the descriptor
// leaves out are kept, `value`, `writable`, `get` and `set` start anew.
class D {
  static get a(): any {
    return 1;
  }
  static set b(_v: any) {}
  static f: any = 1;
  static m(): any {
    return "m";
  }
}
const any: any = D;
const show = (k: string): string => {
  const d: any = Object.getOwnPropertyDescriptor(D, k);
  if (!d) return "absent";
  return Object.keys(d)
    .map((q) => q + "=" + (typeof d[q] === "function" ? "fn" : String(d[q])))
    .join(",");
};
const attempt = (name: string, f: () => unknown): void => {
  let r: string;
  try {
    r = String(f());
  } catch (e) {
    r = String(e);
  }
  console.log(name + ": " + r);
};
const define = (name: string, k: string, d: PropertyDescriptor): void =>
  attempt(name, () => {
    Object.defineProperty(D, k, d);
    return show(k) + " | " + typeof any[k] + " | " + Object.getOwnPropertyNames(D).join();
  });

define("getter to value", "a", { value: 5 });
attempt("read", () => D.a + any.a);
define("value again", "a", { value: 6, writable: true });
attempt("assign", () => {
  D.a = 7;
  return D.a + any.a;
});
define("setter to writable", "b", { writable: true });
attempt("assign", () => {
  D.b = 8;
  return any.b;
});
define("field to getter", "f", { get: () => "got" });
attempt("read", () => D.f + any.f);
define("getter to field", "f", { value: "v" });
attempt("read", () => D.f + any.f);
define("writable field", "f", { value: "w", writable: true });
attempt("assign", () => {
  D.f = 3;
  return D.f + any.f;
});
define("method to getter", "m", { get: () => () => "from getter" });
attempt("call", () => D.m() + any.m());
define("getter to method", "m", { value: () => "late" });
attempt("call", () => D.m() + any.m());
define("new getter", "n", { get: () => 1 });
define("fixed getter to value", "n", { value: 1 });
define("enumerable getter", "e", { get: () => 1, enumerable: true, configurable: true });
define("enumerable value", "e", { value: 2 });
attempt("keys", () => Object.keys(D).join());
attempt("delete", () => delete any.e);
attempt("deleted", () => show("e") + " " + any.e);
