// An async generator's yield* awaits the delegate's next result, so a then getter's function runs.
const inner: any = {
  [Symbol.asyncIterator]() {
    return {
      next() {
        return {
          get then() {
            return function (resolve: any) {
              console.log("then called", typeof this);
              resolve({ value: 1, done: true });
            };
          },
        };
      },
    };
  },
};
async function* outer() {
  const r = yield* inner;
  console.log("delegate done", r);
}
outer().next().then((v: any) => console.log("outer", v.done));
