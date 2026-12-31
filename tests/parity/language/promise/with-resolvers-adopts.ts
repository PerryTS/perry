// The functions of `Promise.withResolvers()` are resolving functions: resolve
// follows a promise or a thenable, and the first call of either decides.
const log = (name: string) => [
  (value: any) => console.log(name, "fulfilled", value),
  (error: any) => console.log(name, "rejected", error),
];
const native: any = Promise.withResolvers();
native.promise.then(...log("promise"));
native.resolve(Promise.resolve(1));
native.resolve(2);

const thenable: any = Promise.withResolvers();
thenable.promise.then(...log("thenable"));
thenable.resolve({ then: (resolve: any) => resolve(3) });
thenable.reject("too late");

const pending: any = Promise.withResolvers();
pending.promise.then(...log("pending"));
pending.resolve(new Promise((resolve) => setTimeout(resolve, 1, 4)));
pending.reject("too late");

const rejected: any = Promise.withResolvers();
rejected.promise.then(...log("rejected"));
rejected.resolve(Promise.reject(5));

const plain: any = Promise.withResolvers();
plain.promise.then(...log("plain"));
plain.resolve(6);
const failed: any = Promise.withResolvers();
failed.promise.then(...log("failed"));
failed.reject(7);
failed.resolve(8);
console.log(JSON.stringify([plain.resolve.name, plain.resolve.length, plain.reject.name, plain.reject.length]));
