// A promise cannot be cloned: DataCloneError, with the promise named as V8
// names an object. An instance of a class that extends Promise, frozen or not,
// is no exception.
class P<T> extends Promise<T> {}
const attempt = (name: string, value: any) => {
  try {
    structuredClone(value);
    console.log(name, "cloned");
  } catch (error: any) {
    console.log(name, error.name, error.code, name === "native" || name === "nested" ? error.message : "");
  }
};
const make = () => new P<number>((resolve) => resolve(1));
attempt("native", Promise.resolve(1));
attempt("nested", { a: [Promise.resolve(1)] });
attempt("subclass", make());
attempt("frozen subclass", Object.freeze(make()));
const own: any = make();
own.x = 1;
attempt("frozen subclass with a key", new Map([[1, Object.freeze(own)]]));
