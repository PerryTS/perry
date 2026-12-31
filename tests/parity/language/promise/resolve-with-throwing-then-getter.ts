// A `then` getter of a native promise that throws rejects the promise that is
// resolved with it (ECMA-262 27.2.1.3.2 step 9): the error does not leave the
// resolve function. The getter runs once.
const failure = new Error("then getter");
let reads = 0;
const make = (): any =>
  Object.defineProperty(Promise.resolve(1), "then", {
    get() {
      reads++;
      throw failure;
    },
  });
const report = (name: string, promise: Promise<any>) =>
  promise.then(
    () => console.log(name, "fulfilled"),
    (error) => console.log(name, "rejected", error === failure),
  );
const attempt = (name: string, resolve: (value: any) => void) => {
  try {
    resolve(make());
    console.log(name, "returned");
  } catch (error) {
    console.log(name, "threw", error === failure);
  }
};
class P<T> extends Promise<T> {}

const plain = Promise.withResolvers<any>();
report("withResolvers", plain.promise);
attempt("withResolvers", plain.resolve);
plain.resolve("too late");

const derived: any = P.withResolvers<any>();
report("subclass", derived.promise);
attempt("subclass", derived.resolve);

report("executor", new Promise((resolve) => attempt("executor", resolve)));
report("callback", Promise.resolve(0).then(make));
setTimeout(() => console.log("reads", reads), 1);
