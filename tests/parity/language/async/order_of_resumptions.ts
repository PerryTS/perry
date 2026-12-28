// The order of resumptions, to the tick, beside nextTick, queueMicrotask and
// reactions, for each way an awaited promise can be settled or observed.
const log: string[] = [];
const ticks = (name: string, n: number) => {
  let p = Promise.resolve();
  for (let i = 0; i < n; i++) p = p.then(() => { log.push(name + i); });
  return p;
};
class Sub<T> extends Promise<T> {}
const ownThen = () => {
  const p: any = Promise.resolve("own then");
  p.then = function (f: any, r: any) { log.push("own then called"); return Promise.prototype.then.call(this, f, r); };
  return p;
};
const ownCtor = () => { const p: any = Promise.resolve("own ctor"); p.constructor = Sub; return p; };

const cases: [string, () => any][] = [
  ["null", () => null],
  ["fulfilled", () => Promise.resolve(1)],
  ["rejected", () => Promise.reject(new Error("r"))],
  ["pending by job", () => new Promise((r) => queueMicrotask(() => r(2)))],
  ["pending by tick", () => new Promise((r) => process.nextTick(r, 3))],
  ["pending reject", () => new Promise((_, j) => queueMicrotask(() => j(new Error("pr"))))],
  ["resolved by promise", () => new Promise((r) => r(Promise.resolve(4)))],
  ["async", async () => { await null; return 5; }],
  ["async nested", async () => (async () => { await null; return 6; })()],
  ["thenable", () => ({ then(f: any) { log.push("then"); f(7); } })],
  ["late thenable", () => ({ then(f: any) { queueMicrotask(() => f(8)); } })],
  ["subclass", () => Sub.resolve(9)],
  ["pending subclass", () => new Sub((r) => queueMicrotask(() => r(10)))],
  ["own then", ownThen],
  ["own constructor", ownCtor],
];
for (const [name, make] of cases) {
  log.push("# " + name);
  const run = async (id: string) => {
    log.push(id + " start");
    try { log.push(id + " " + (await make())); } catch (e: any) { log.push(id + " E " + e.message); }
    process.nextTick(() => log.push(id + " tick"));
    queueMicrotask(() => log.push(id + " micro"));
    await null;
    log.push(id + " second");
    return id;
  };
  const a = run("a").then((v) => log.push(v + " done"));
  const t = ticks("t", 9);
  const b = run("b");
  b.finally(() => log.push("b finally"));
  await Promise.all([a, t, b]);
}

// One promise with an await and other reactions, in each order of arrival.
for (const order of ["await first", "then first", "awaits only", "await between"]) {
  log.push("# shared " + order);
  let open: (v: string) => void = () => {};
  const p = new Promise<string>((r) => (open = r));
  const wait = async (id: string) => { log.push(id + (await p)); await null; log.push(id + "2"); };
  const then = (id: string) => p.then((v) => log.push(id + v));
  const running: any[] = [];
  if (order === "await first") running.push(wait("w1 "), then("t1 "), wait("w2 "));
  if (order === "then first") running.push(then("t1 "), wait("w1 "), then("t2 "));
  if (order === "awaits only") running.push(wait("w1 "), wait("w2 "), wait("w3 "));
  if (order === "await between") running.push(wait("w1 "), p.catch(() => 0), wait("w2 "), p.finally(() => log.push("f")));
  process.nextTick(() => log.push("tick"));
  queueMicrotask(() => { open("go"); log.push("opened"); open("no"); });
  await Promise.all(running);
}

// The combinators over running calls.
const call = async (n: number, bad = false) => { await null; if (n % 2) await null; if (bad) throw n; return n; };
log.push("# combinators");
const show = (id: string) => [(v: any) => log.push(id + JSON.stringify(v)), (e: any) => log.push(id + "E" + (e.errors ?? e))] as const;
await Promise.all([
  Promise.all([call(1), call(2), 3, call(4)]).then(...show("all ")),
  Promise.all([]).then(...show("all0 ")),
  Promise.all([call(1), call(2, true), call(3, true)]).then(...show("allE ")),
  Promise.allSettled([call(1), call(2, true), 3]).then(...show("settled ")),
  Promise.any([call(1, true), call(2), call(3)]).then(...show("any ")),
  Promise.any([call(1, true), call(2, true)]).then(...show("anyE ")),
  Promise.race([call(1), call(2)]).then(...show("race ")),
  ticks("c", 8),
]);
const sparse: any[] = [call(5), , call(6)] as any;
log.push(JSON.stringify(await Promise.all(sparse)));
log.push(JSON.stringify(await Promise.all(new Set([call(7), call(8)]))));
console.log(log.join("\n"));
