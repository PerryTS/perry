// Each fact the short road of an awaited subclass instance rests on, changed
// after the class was used.
const log: string[] = [];
async function use(label: string, C: any) {
  let out: unknown;
  try {
    out = await new C((r: any) => r("v"));
  } catch (err: any) {
    out = "threw " + err.name;
  }
  await null;
  console.log(label, out, log.splice(0).join(" "));
}
const make = () => class Sub extends Promise<any> {};
const logged = (name: string, body: any) =>
  function (this: any, ...args: any[]) {
    log.push(name);
    return body.apply(this, args);
  };

const nativeThen = Promise.prototype.then;
{
  const C = make();
  await use("untouched", C);
  C.prototype.then = logged("class then", nativeThen) as any;
  await use("then on the class", C);
  delete (C.prototype as any).then;
  await use("then removed", C);
}
{
  const C = make();
  await use("before", C);
  const p: any = new C((r) => r(1));
  p.then = logged("own then", nativeThen);
  console.log(await p, log.splice(0).join());
  const q: any = new C((r) => r(2));
  q.then = 5;
  console.log((await q) === q);
  const g: any = new C((r) => r(3));
  Object.defineProperty(g, "then", { get: logged("getter", () => nativeThen) });
  console.log(await g, log.splice(0).join());
  const t: any = new C((r) => r(3));
  Object.defineProperty(t, "then", { get() { throw new RangeError("then"); } });
  await (async () => t)().catch((err) => console.log(err.name));
}
{
  const C = make();
  await use("before", C);
  const p: any = new C((r) => r(1));
  p.constructor = Promise;
  console.log(await p, p.then(() => 0) instanceof C);
  const q: any = new C((r) => r(1));
  q.constructor = undefined;
  console.log(await q, q.then(() => 0) instanceof C);
  const bad: any = new C((r) => r(1));
  bad.constructor = 7;
  await (async () => await bad)().catch((err) => console.log(err.name));
  const g: any = new C((r) => r(1));
  Object.defineProperty(g, "constructor", { get: logged("constructor", () => C) });
  console.log(await g, log.splice(0).length > 0);
}
{
  const C = make();
  await use("before", C);
  Object.defineProperty(C, Symbol.species, { configurable: true, get: logged("species", () => Promise) });
  await use("species", C);
  Object.defineProperty(C, Symbol.species, { configurable: true, value: null });
  await use("species null", C);
  Object.defineProperty(C, Symbol.species, { configurable: true, value: 3 });
  await use("species number", C);
  Object.defineProperty(C, Symbol.species, { configurable: true, get() { throw new EvalError("s"); } });
  await use("species throws", C);
}
{
  const C = make();
  await use("before", C);
  C.prototype.constructor = class Other extends C {
    constructor(f: any) {
      super(f);
      log.push("other");
    }
  } as any;
  await use("constructor on the class", C);
}
{
  const C = make();
  await use("before", C);
  class Middle extends Promise<any> {
    constructor(f: any) {
      super(f);
      log.push("middle");
    }
  }
  Object.setPrototypeOf(C, Middle);
  await use("another superclass", C);
}
{
  const C = make();
  await use("before", C);
  Object.setPrototypeOf(C, Function.prototype);
  await use("no superclass", C).catch((err) => console.log(err.name));
}
{
  // A class that is made again each time, and a throwing species in a chain.
  const kinds = [make(), make()];
  for (const K of kinds) K.prototype.toString = () => "k";
  console.log(kinds[0] !== kinds[1], (await new kinds[0]((r) => r(1))) + (await new kinds[1]((r) => r(2))));
}
{
  const C = make();
  process.on("unhandledRejection", (reason: any) => console.log("unhandled", reason.message));
  new C((_, reject) => reject(new Error("alone")));
  const handled = new C((_, reject) => reject(new Error("awaited")));
  await handled.catch((err) => console.log(err.message));
  (async () => new C((_, reject) => reject(new Error("returned"))))().catch((err) => console.log(err.message));
  await new Promise((r) => setTimeout(r, 5));
}
{
  // Garbage between the steps.
  const C = make();
  let total = 0;
  for (let i = 0; i < 60; i++) {
    const p = new C((r) => (i % 2 ? r({ v: i }) : setTimeout(r, 0, { v: i })));
    const junk = [];
    for (let k = 0; k < 100; k++) junk.push({ k });
    total += (await p).v + junk.length;
  }
  console.log(total);
}
