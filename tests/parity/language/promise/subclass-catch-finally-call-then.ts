// `catch` and `finally` call the receiver's own `then` (ECMA-262 27.2.5.1 and
// 27.2.5.3): one that the class declares, inherits, or is given later.
const kinds = (...args: any[]) => args.map((a) => typeof a).join();
class Declared<T> extends Promise<T> {
  then(...args: any[]): any {
    console.log("Declared.then", kinds(...args));
    return (super.then as any)(...args);
  }
}
class Inherits<T> extends Declared<T> {}
class Getter<T> extends Promise<T> {
  get then(): any {
    console.log("get then");
    return super.then;
  }
}
class Patched<T> extends Promise<T> {}
class Plain<T> extends Promise<T> {}

const make = (C: any) => new C((resolve: any) => resolve(1));
for (const C of [Declared, Inherits, Getter, Plain]) {
  console.log(C.name);
  console.log(make(C).catch(() => 0) instanceof C, make(C).finally(() => 0) instanceof C);
}
const patched = make(Patched);
(Patched.prototype as any).then = function (...args: any[]) {
  console.log("Patched.then", this === patched, kinds(...args));
  return "result";
};
console.log(patched.catch(() => 0), patched.finally(() => 0), patched.finally(5));
const detached = patched.catch;
console.log(detached.call(patched, () => 0), patched["catch"]());
(Patched.prototype as any).then = 1;
for (const name of ["catch", "finally"]) {
  try {
    patched[name](() => 0);
  } catch (error) {
    console.log(name, error instanceof TypeError);
  }
}
