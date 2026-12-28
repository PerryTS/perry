// Async generators driven by hand and by loops: next() without waiting,
// return() and throw() in the middle, yield* and loops left early.
const log: string[] = [];
const show = (v: any) => JSON.stringify(v);
async function* source(name: string, n: number, pause = false): AsyncGenerator<any, string, any> {
  const state = { sent: [] as any[] };
  try {
    for (let i = 0; i < n; i++) {
      if (pause) await null;
      const sent = yield name + i;
      state.sent.push(sent);
    }
    return name + " end " + show(state.sent);
  } catch (e) {
    log.push(name + " caught " + e);
    await null;
    yield name + " recovered";
    return "after throw";
  } finally {
    log.push(name + " finally");
    await null;
  }
}
for (const pause of [false, true]) {
  const g = source("q", 3, pause);
  const asked = [g.next("x"), g.next("a"), g.next("b"), g.next("c"), g.next("late")];
  asked.forEach((p, i) => p.then((v) => log.push(i + show(v))));
  for (let i = 0; i < 12; i++) { await null; log.push("." + i); }
  await Promise.all(asked);

  const r = source("r", 3, pause);
  log.push(show(await r.next()), show(await r.return("R")), show(await r.next()));
  const t = source("t", 3, pause);
  log.push(show(await t.next()), show(await t.throw("T")), show(await t.next()), show(await t.next()));
  const fresh = source("n", 1, pause);
  log.push(await fresh.throw("early").then(show, (e) => "R " + e), show(await fresh.next()));
  const mixed = source("m", 5, pause);
  log.push(show(await Promise.allSettled([mixed.next(), mixed.return("x"), mixed.next(), mixed.throw("z")])));

  for await (const v of source("brk", 5, pause)) { log.push(v); if (v === "brk1") break; }
  try { for await (const v of source("thr", 5, pause)) { throw v; } } catch (e) { log.push("out " + e); }
  const early = async () => { for await (const v of source("ret", 5, pause)) { await null; return v; } };
  log.push("early " + (await early()));
}
function* sync(): Generator<any, string, any> {
  try { const got = yield Promise.resolve(1); log.push("sync got " + got); yield 2; return "sync end"; } finally { log.push("sync finally"); }
}
async function* over(it: any): AsyncGenerator<any, any, any> { const r = yield* it; log.push("result " + r); yield "last"; }
for (const make of [() => sync(), () => source("in", 2), () => [Promise.resolve("p"), "q"], () => "ab"]) {
  const g = over(make());
  log.push(show(await g.next()), show(await g.next("s1")), show(await g.next("s2")), show(await g.next()));
  const h = over(make());
  await h.next();
  log.push(await h.return("stop").then(show, (e) => "R " + e));
  const k = over(make());
  await k.next();
  log.push(await k.throw("bang").then(show, (e) => "R " + (e?.name ?? e)));
}
const o = { k: 3, async *gen(this: any, ...a: number[]) { for (const x of a) { const v = { x }; await null; yield v.x * this.k + arguments.length; } } };
const got: number[] = [];
for await (const x of o.gen(1, 2, 3)) got.push(x);
log.push(got.join());
console.log(log.join("\n"));
