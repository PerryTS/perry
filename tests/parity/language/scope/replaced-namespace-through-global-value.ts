// The global object handed on as a value: a store of a namespace's name on it
// replaces the binding, and later calls read the new holder.
const none: any = JSON.parse("{}");
const target: any = none.a ? none : globalThis;
const attempt = (name: string, f: () => unknown) => {
  try { console.log(name, f()); } catch (e) { console.log(name, (e as Error).name); }
};
target.Number = () => "replaced";
attempt("call", () => Number("5"));
attempt("member", () => Number.parseFloat("1.5"));
attempt("member, definition in the argument", () => Number.parseFloat((() => "1.5")()));
target.Reflect = { ownKeys: () => "replaced" };
attempt("namespace object", () => Reflect.ownKeys({ a: 1 }));
attempt("namespace object, absent", () => Reflect.has({ a: 1 }, "a"));
