// An object whose prototype is an instance of a class that extends Promise is
// no promise: resolve() makes a new one, structuredClone copies the object, and
// the instance's own promise can be resolved with it.
class A<T> extends Promise<T> {}
const attempt = (name: string, f: () => any) => {
  try {
    console.log(name, f());
  } catch (e: any) {
    console.log(name, "throws", e?.name, e?.message);
  }
};
const instance = A.resolve(1);
const resolvedToItself = (value: any) => {
  const made: any = A.resolve(value);
  made.catch(() => {});
  return [made === value, made instanceof A];
};
attempt("Object.create", () => resolvedToItself(Object.create(instance)));
attempt("prototype of a function", () => {
  function F() {}
  F.prototype = instance;
  return resolvedToItself(new (F as any)());
});
attempt("the instance", () => resolvedToItself(instance));
attempt("clone", () => structuredClone(Object.create(instance)));
attempt("clone with a key", () => structuredClone(Object.assign(Object.create(instance), { id: 7 })));
attempt("own then", () => {
  const derived: any = Object.create(instance);
  derived.then = (done: any) => done("derived");
  const made: any = A.resolve(derived);
  made.then((v: any) => console.log("own then gives", v));
  return [made === derived, made instanceof A];
});

let resolve: any;
const pending: any = new A((r) => (resolve = r));
const derived: any = Object.create(pending);
derived.then = (done: any) => done("from the derived object");
pending.then(
  (v: any) => console.log("resolved", v),
  (e: any) => console.log("rejected", e.message),
);
resolve(derived);
