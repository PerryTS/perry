// A Proxy around a function is callable: groupBy, fromAsync and a promise that
// is resolved with a thenable call it, and a Proxy around an object is not.
const attempt = async (name: string, run: () => unknown) => {
  try {
    console.log(name, await run());
  } catch (e: any) {
    console.log(name, `${e.name}: ${e.message}`);
  }
};
const proxied = <T extends object>(target: T, handler: ProxyHandler<T> = {}) => new Proxy(target, handler) as any;
const parity = proxied((n: number) => (n % 2 ? "odd" : "even"));
await attempt("Object.groupBy", () => JSON.stringify(Object.groupBy([1, 2, 3], parity)));
await attempt("Map.groupBy", () => JSON.stringify([...Map.groupBy([1, 2, 3], parity)]));
await attempt("apply trap", () =>
  JSON.stringify(Object.groupBy([1, 2], proxied(() => "", { apply: (_t, self, args) => `${self} ${args}` }))));
const fromAsync = (Array as any).fromAsync;
await attempt("fromAsync", () => fromAsync.call(Array, [1, 2], proxied((n: number) => n * 2)));
await attempt("fromAsync, async", () => fromAsync.call(Array, [1, 2], proxied(async (n: number) => n * 3)));
for (const bad of [proxied({}), {}, 5]) {
  await attempt("Object.groupBy refuses", () => Object.groupBy([1], bad));
  await attempt("Map.groupBy refuses", () => Map.groupBy([1], bad));
  await attempt("fromAsync refuses", () => fromAsync.call(Array, [1], bad));
}
const thenable: any = { then: proxied(function (this: unknown, done: any) { done(`resolved ${this === thenable}`); }) };
await attempt("await", async () => await thenable);
await attempt("Promise.resolve", () => Promise.resolve(thenable));
await attempt("executor", () => new Promise((done) => done(thenable)));
await attempt("returned from then", () => Promise.resolve().then(() => thenable));
await attempt("returned from async", async () => thenable);
await attempt("Promise.all", async () => JSON.stringify(await Promise.all([thenable, 1])));
await attempt("Promise.race", () => Promise.race([thenable]));
await attempt("for await", async () => { const all: any[] = []; for await (const x of [thenable]) all.push(x); return all.join(); });
await attempt("rejects", () => Promise.resolve({ then: proxied((_: any, fail: any) => fail(new Error("no"))) }));
await attempt("throws", () => Promise.resolve({ then: proxied(() => { throw new Error("thrown"); }) }));
await attempt("class field", async () => { class T { then = proxied((done: any) => done("field")); } return await (new T() as any); });
await attempt("proxied object", async () => await proxied({ then: proxied((done: any) => done("both")) }));
await attempt("not callable", async () => typeof (await ({ then: proxied({}) } as any)).then);
await attempt("then(object proxy)", () => Promise.resolve("kept").then(proxied({})));
