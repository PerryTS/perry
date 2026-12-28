// `await`, `then` and an async return of a Promise subclass instance: which
// reads and constructions the program can see, their order, and their ticks.
const log: string[] = [];
const flush = async (label: string) => {
  for (let i = 0; i < 12; i++) await null;
  console.log(label, log.splice(0).join(" "));
};
const ticks = (n: number) => {
  let p = Promise.resolve();
  for (let i = 1; i <= n; i++) p = p.then(() => void log.push("t" + i));
};

class Plain extends Promise<any> {}
class Deep extends Plain {}
class Own extends Promise<any> {
  constructor(executor: any) {
    log.push("construct");
    super(executor);
  }
}
class Field extends Promise<any> {
  tag = log.push("field");
}
class Private extends Promise<any> {
  #secret = 7;
  read() {
    return this.#secret;
  }
}
class Method extends Promise<any> {
  twice() {
    return this.then((v) => v * 2);
  }
}
class Then extends Promise<any> {
  then(a?: any, b?: any): any {
    log.push("then");
    return super.then(a, b);
  }
}
class Species extends Promise<any> {
  static get [Symbol.species]() {
    log.push("species");
    return Promise;
  }
}
class Target extends Promise<any> {
  constructor(executor: any) {
    super(executor);
    log.push(new.target.name);
  }
}

for (const C of [Promise, Plain, Deep, Own, Field, Private, Method, Then, Species, Target] as any[]) {
  log.length = 0;
  const p = new C((r: any) => r(5));
  console.log(C.name, p.constructor === C, p.constructor.name, p instanceof C, p instanceof Promise, Object.keys(p).join());
  const start = log.splice(0).join(" ");
  ticks(6);
  const v = await p;
  log.push("got" + v);
  await flush(C.name + " [" + start + "]");

  ticks(6);
  (async () => p)().then((w) => log.push("returned" + w));
  await flush(C.name + " async return");

  ticks(6);
  Promise.resolve(p).then((w) => log.push("resolved" + w));
  new Promise((r) => r(p)).then((w) => log.push("adopted" + w));
  await flush(C.name + " resolve");

  const q = p.then((w: number) => w + 1);
  console.log(q.constructor.name, q instanceof C, await q);
  await flush(C.name + " then");
  try {
    await C.reject(new Error("no"));
  } catch (err: any) {
    log.push(err.message);
  }
  await flush(C.name + " reject");
  const late = new C((r: any) => setTimeout(r, 1, "late"));
  log.push(await late);
  await flush(C.name + " pending");
  console.log((await C.all([1, p])).join(), await C.race([new Promise(() => {}), 2]), await C.resolve(3), C.all([]) instanceof C);
  const w = C.withResolvers();
  w.resolve("w");
  console.log(w.promise instanceof C, await w.promise, (await C.allSettled([p]))[0].status, await C.any([p]));
  log.length = 0;
  const order: string[] = [];
  await p.finally(() => order.push("finally")).then(() => order.push("then"));
  console.log(order.join());
  log.length = 0;
}
console.log(new Private(() => {}).read(), await new Method((r) => r(4)).twice());

// A thenable or a promise as the value: `await` goes on with it.
{
  const inner = { then: (r: any) => { log.push("inner"); r("deep"); } };
  console.log(await new Plain((r) => r(inner)), await new Plain((r) => r(new Plain((s) => s("nested")))));
  console.log(await new Plain((r) => { r(1); r(2); throw new Error("ignored"); }));
  await new Plain(() => { throw new RangeError("executor"); }).catch((err) => console.log(err.name));
  for (const bad of [undefined, null, 1, {}]) {
    try {
      new (Plain as any)(bad);
    } catch (err: any) {
      console.log(err.name);
    }
  }
  await flush("values");
}
{
  const made = Reflect.construct(Plain, [(r: any) => r(1)], Deep);
  console.log(made.constructor.name, await made, Object.getPrototypeOf(made) === Deep.prototype);
  function Other() {}
  Other.prototype = Object.create(Plain.prototype);
  const other: any = Reflect.construct(Plain, [(r: any) => r(2)], Other as any);
  console.log(other instanceof Plain, Object.getPrototypeOf(other) === Other.prototype, await other);
}
