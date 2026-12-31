// The instances that `C.resolve`, `C.reject`, `then`, `catch`, `finally` and
// the combinators make of a Promise subclass: who is asked, in which order, on
// which tick the result settles, and what a later change of the class does.
const log: string[] = [];
const flush = async (label: string) => {
  for (let i = 0; i < 14; i++) await null;
  console.log(label, log.splice(0).join(" "));
};
const ticks = (n: number) => {
  let p = Promise.resolve();
  for (let i = 1; i <= n; i++) p = p.then(() => void log.push("t" + i));
};
const logged = (name: string, body: any) =>
  function (this: any, ...args: any[]) {
    log.push(name);
    return body.apply(this, args);
  };

class Sub extends Promise<any> {}
class Deep extends Sub {}

const describe = (p: any, C: any) =>
  [p instanceof C, Object.getPrototypeOf(p) === C.prototype, p.constructor === C, Object.keys(p).length,
    Object.getOwnPropertyNames(p).length, Object.prototype.toString.call(p)].join();

for (const C of [Sub, Deep] as any[]) {
  console.log(C.name, describe(C.resolve(1), C), describe(C.resolve(1).then(), C), describe(C.resolve(1).catch(null), C));
  const lost = C.reject(new Error("x"));
  console.log(describe(lost, C), describe(lost.catch(() => 0), C), describe(C.resolve(1).finally(() => 0), C));

  // Each kind of value, and the tick it arrives on.
  ticks(8);
  const nested = C.resolve("n");
  const plain = Promise.resolve("p");
  C.resolve(5).then((v: any) => log.push("number" + v));
  C.resolve({ v: 1 }).then((v: any) => log.push("object" + v.v));
  C.resolve(plain).then((v: any) => log.push("plain" + v));
  C.resolve({ then: (r: any) => { log.push("called"); r("th"); } }).then((v: any) => log.push("thenable" + v));
  C.resolve(5).then(() => nested).then((v: any) => log.push("fromHandler" + v));
  C.resolve(5).then(() => plain).then((v: any) => log.push("plainFromHandler" + v));
  C.reject(new Error("no")).then(() => 0, (e: any) => log.push("caught" + e.message));
  C.resolve(5).then(() => { throw new Error("thrown"); }).catch((e: any) => log.push(e.message));
  C.resolve(7).then(null, () => 0).then((v: any) => log.push("through" + v));
  C.reject(new Error("r")).then(() => 0).catch((e: any) => log.push("through" + e.message));
  await flush(C.name + " kinds");

  // A pending instance with several reactions, in the order they were added.
  let settle: any;
  const wait = new C((r: any) => (settle = r));
  for (const n of [1, 2, 3]) wait.then((v: any) => log.push(n + v));
  const last = wait.then((v: any) => v + "!");
  ticks(4);
  settle("late");
  log.push(await last);
  await flush(C.name + " pending");
  let refuse: any;
  const no = new C((_: any, r: any) => (refuse = r));
  for (const n of [1, 2]) no.then(null, (e: any) => log.push(n + e));
  no.catch((e: any) => e).then((v: any) => log.push("c" + v));
  refuse("bad");
  await flush(C.name + " pending refused");

  const { promise, resolve, reject } = C.withResolvers();
  console.log(describe(promise, C), resolve.length, resolve.name === "", reject.length);
  resolve(1);
  resolve(2);
  reject(3);
  console.log(await promise);
  ticks(6);
  C.all([1, C.resolve(2), plain]).then((v: any) => log.push("all" + v));
  C.race([plain, 1]).then((v: any) => log.push("race" + v));
  C.try((a: any) => a + 1, 4).then((v: any) => log.push("try" + v));
  C.try(() => { throw new Error("t"); }).catch((e: any) => log.push("try" + e.message));
  await flush(C.name + " statics");
}

// What the program can change afterwards is asked each time.
{
  const same = Sub.resolve(1) as any;
  same.constructor = Deep;
  console.log(describe(same.then(), Deep), same.then().constructor.name);
  same.constructor = undefined;
  console.log(same.then().constructor.name);
  Object.defineProperty(same, "constructor", { get: logged("constructor", () => Sub) });
  same.then();
  await flush("constructor getter");
}
{
  class Species extends Promise<any> {}
  console.log(Species.resolve(1).then().constructor.name);
  Object.defineProperty(Species, Symbol.species, { configurable: true, get: logged("species", () => Deep) });
  console.log(Species.resolve(1).then().constructor.name, Species.resolve(1).constructor.name);
  await flush("species getter");
  class Below extends Species {}
  console.log(Below.resolve(1).then().constructor.name);
  await flush("species inherited");
  Object.defineProperty(Species, Symbol.species, { configurable: true, value: undefined });
  console.log(Below.resolve(1).then().constructor.name);
  Object.defineProperty(Species, Symbol.species, { configurable: true, value: {} });
  try { Below.resolve(1).then(); } catch (err: any) { console.log(err.name); }
  delete (Species as any)[Symbol.species];
  console.log(Below.resolve(1).then().constructor.name);
}
{
  // Every way a class can own the key, and the key of %Promise% itself.
  class Getter extends Promise<any> { static get [Symbol.species]() { log.push("get"); return Sub; } }
  class UnderGetter extends Getter {}
  for (const C of [Getter, UnderGetter] as any[]) {
    const p = C.resolve(1);
    console.log(C.name, p.then((v: any) => v).constructor.name, p.then().constructor.name, await p);
    await flush(C.name);
  }
  const original = Object.getOwnPropertyDescriptor(Promise, Symbol.species)!;
  const names = () => [Sub, Deep].map((C: any) => C.resolve(1).then((v: any) => v).constructor.name).join();
  console.log(names());
  Object.defineProperty(Promise, Symbol.species, { configurable: true, get: logged("Promise species", () => Deep) });
  console.log(names());
  await flush("getter on Promise");
  await Sub.resolve(1);
  await flush("await reads it");
  Object.defineProperty(Promise, Symbol.species, { configurable: true, get: original.get });
  console.log(names());
  delete (Promise as any)[Symbol.species];
  console.log(Sub.resolve(1).then().constructor === Promise);
  Object.defineProperty(Promise, Symbol.species, original);
  console.log(names());
}
{
  class Own extends Promise<any> {
    static made = 0;
    static [Symbol.toStringTag] = "tagged";
    extra() { return "extra"; }
    constructor(f: any) {
      super(f);
      Own.made++;
    }
  }
  class Under extends Own {}
  const q: any = Under.resolve(1).then((v) => v);
  console.log(q.extra(), await q, Own.made);
  class Statics extends Promise<any> {
    static label = "s";
    static [Symbol.iterator] = 1;
    twice() { return this.then((v) => v * 2); }
  }
  const t: any = Statics.resolve(4);
  console.log(t.twice() instanceof Statics, await t.twice(), t.twice().constructor.label);
}
{
  class Patched extends Promise<any> {}
  const own = Promise.prototype.then;
  await Patched.resolve(1);
  Patched.prototype.then = logged("then", own) as any;
  console.log(await Patched.resolve(2), await Patched.resolve(3).then((v) => v + 1));
  await flush("then on the class");
  const late: any = Patched.resolve(1).then();
  late.then = logged("own then", own);
  await late;
  await flush("own then");
}
{
  // A value that gets a `then` after it was stored, passed on without a handler.
  const value: any = {};
  const held = Sub.resolve(value);
  const passed = held.then(null, () => 0);
  value.then = (r: any) => { log.push("late then"); r("from it"); };
  console.log(await passed);
  await flush("late then");
}
{
  // The superclass moved after the class was used.
  class Moved extends Promise<any> {}
  class Counted extends Promise<any> {
    constructor(f: any) {
      super(f);
      log.push("counted");
    }
  }
  await Moved.resolve(1);
  Object.setPrototypeOf(Moved, Counted);
  await Moved.resolve(1).then();
  await flush("another superclass");
}
{
  // `resolve` asks the instance for its `constructor`, also when that is a getter.
  class Other extends Promise<any> {}
  class Named extends Promise<any> {}
  Object.defineProperty(Named.prototype, "constructor", { get: () => (log.push("get"), Other) });
  const p = new Named((r) => r(1));
  console.log(Named.resolve(p) === p, Other.resolve(p) === p);
  await flush("constructor getter");
}
{
  // `Promise`'s own functions with another receiver.
  const r = Promise.resolve.call(Sub, 1) as any;
  console.log(describe(r, Sub), describe(Promise.prototype.then.call(r, null, null), Sub));
  console.log(describe(Promise.reject.call(Sub, 1).catch(() => 0), Sub), describe(Promise.all.call(Sub, []), Sub));
  const bound = Reflect.construct(Sub, [(f: any) => f(1)], Deep) as any;
  console.log(describe(bound, Deep), describe(bound.then(), Deep));
  const target: any[] = [];
  function seen(this: any, f: any) { target.push(new.target, this); f(1); }
  new Sub(seen as any);
  console.log(target[0], target[1] === undefined || target[1] === globalThis);
  try { new Sub((() => { throw new RangeError("in"); }) as any).catch((e: any) => log.push(e.name)); } catch { log.push("out"); }
  await flush("executor throws");
}
{
  const seen: string[] = [];
  process.on("unhandledRejection", (reason: any, p: any) => {
    seen.push(reason.message + (p instanceof Promise));
  });
  Sub.reject(new Error("a"));
  Sub.resolve(1).then(() => { throw new Error("b"); });
  Sub.reject(new Error("c")).then(() => 0);
  Sub.reject(new Error("d")).catch(() => 0);
  await new Promise((r) => setTimeout(r, 5));
  console.log(seen.sort().join());
}
