// A promise resolved with itself is rejected with a TypeError (ECMA-262
// 27.2.1.3.2 step 7), whichever way it was made.
const report = (name: string) => [
  () => console.log(name, "fulfilled"),
  (error: any) => console.log(name, error instanceof TypeError, error.message),
];
class P<T> extends Promise<T> {}
const [f1, r1] = report("executor");
let resolve1: any;
const p1: any = new Promise((resolve) => (resolve1 = resolve));
resolve1(p1);
p1.then(f1, r1);

const [f2, r2] = report("withResolvers");
const w2: any = Promise.withResolvers();
w2.resolve(w2.promise);
w2.reject(new Error("too late"));
w2.promise.then(f2, r2);

const [f3, r3] = report("then");
const p3: any = Promise.resolve(1).then(() => p3);
p3.then(f3, r3);

const [f4, r4] = report("async function");
const p4: any = (async () => {
  await null;
  return p4;
})();
p4.then(f4, r4);

const [f5, r5] = report("subclass");
let resolve5: any;
const p5: any = new P((resolve) => (resolve5 = resolve));
resolve5(p5);
p5.then(f5, r5);

const [f6, r6] = report("subclass then");
const p6: any = P.resolve(1).then(() => p6);
p6.then(f6, r6);

const [f7, r7] = report("subclass withResolvers");
const w7: any = P.withResolvers();
w7.resolve(w7.promise);
w7.promise.then(f7, r7);

// The check comes before the read of `then`.
let reads = 0;
let resolve8: any;
const p8: any = new P((resolve) => (resolve8 = resolve));
Object.defineProperty(p8, "then", {
  get() {
    reads++;
    return undefined;
  },
});
resolve8(p8);
console.log("reads of then", reads);
Promise.prototype.then.call(p8, ...report("own then"));
