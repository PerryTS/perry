// A return() or throw() of an async generator suspended in `yield*` goes to the
// inner iterator, and what comes back passes the enclosing catch and finally.
const log: string[] = [];
const text = (v: any): string =>
  v instanceof Error ? v.name + ":" + (v instanceof TypeError ? "" : v.message)
    : v instanceof Promise ? "promise"
    : v && typeof v === "object" ? "{" + Object.keys(v).map((k) => k + ":" + text(v[k])).join() + "}" : String(v);
const settle = (p: Promise<any>) => p.then((v) => text(v), (e) => "rejected " + text(e));
const tick = () => new Promise<void>((r) => setTimeout(r, 0));

async function* counting(): any {
  try { yield 1; yield 2; return "inner end"; } finally { log.push("inner finally"); }
}
async function* suspendingClose(): any {
  try { yield 1; yield 2; } finally { await tick(); log.push("inner closed"); yield "closing"; log.push("inner done"); }
}
const iterator = (methods: any) => ({ [Symbol.asyncIterator]: () => ({ n: 0, async next() { return { value: ++this.n, done: this.n > 3 }; }, ...methods }) });
const inners: Record<string, () => any> = {
  counting, suspendingClose,
  "array": () => [1, 2, 3],
  "no methods": () => iterator({}),
  "return only": () => iterator({ async return(v: any) { log.push("return(" + v + ")"); return { value: "R" + v, done: true }; } }),
  "return goes on": () => iterator({ async return(v: any) { log.push("return(" + v + ")"); return { value: "more", done: false }; } }),
  "return rejects": () => iterator({ async return() { throw new Error("no return"); } }),
  "return throws": () => iterator({ return() { throw new Error("thrown return"); } }),
  "return gives a number": () => iterator({ return() { return 5; } }),
  "throw goes on": () => iterator({ async throw(e: any) { log.push("throw(" + text(e) + ")"); return { value: "again", done: false }; } }),
  "throw ends": () => iterator({ async throw(e: any) { return { value: "T", done: true }; } }),
  "throw rejects": () => iterator({ async throw(e: any) { throw new Error("no throw"); } }),
  "next rejects later": () => iterator({ async next() { if ((this as any).n++) throw new Error("late"); return { value: 1, done: false }; } }),
  "value throws": () => iterator({ next() { return { done: false, get value() { throw new Error("value"); } }; } }),
  "yields a promise": () => iterator({ async next() { return { value: Promise.resolve(1), done: false }; }, async return() { return { value: Promise.resolve(2), done: true }; } }),
};
const outers: Record<string, (inner: any) => any> = {
  bare: async function* (inner) { const v = yield* inner; log.push("value " + text(v)); return yield "after"; },
  finally: async function* (inner) { try { yield* inner; log.push("went on"); } finally { log.push("finally"); } yield "after"; },
  "suspending finally": async function* (inner) { try { yield* inner; } finally { await tick(); log.push("f1"); yield "f"; log.push("f2"); } yield "after"; },
  catch: async function* (inner) { try { yield* inner; } catch (e) { log.push("caught " + text(e)); yield "c"; } yield "after"; },
  "nested finally": async function* (inner) {
    try { try { try { yield* inner; } finally { log.push("a"); } } finally { log.push("b"); await tick(); } } catch (e) { log.push("caught " + text(e)); throw e; } finally { log.push("c"); }
  },
  "finally returns": async function* (inner) { try { yield* inner; } finally { return "from finally"; } },
  "finally breaks": async function* (inner) { for (;;) { try { yield* inner; } finally { log.push("f"); break; } } yield "after"; },
  delegated: async function* (inner) { try { return yield* outers.finally(inner); } finally { log.push("outermost"); } },
};
const drivers: Record<string, (it: any) => Promise<any[]>> = {
  return: async (it) => [await settle(it.next()), await settle(it.return("r")), await settle(it.next("n")), await settle(it.next())],
  throw: async (it) => [await settle(it.next()), await settle(it.throw(new Error("x"))), await settle(it.next("n")), await settle(it.next())],
  "return twice": async (it) => [await settle(it.next()), await settle(it.return("r")), await settle(it.return("s")), await settle(it.next())],
  queued: (it) => Promise.all([it.next(), it.next("n"), it.return("r"), it.next(), it.throw(new Error("x"))].map(settle)),
  break: async (it) => { for await (const v of it) return [text(v)]; return ["ended"]; },
};
async function main() {
  for (const d in drivers) for (const o in outers) for (const i in inners) {
    log.length = 0;
    let result: any;
    try { result = await drivers[d](outers[o](inners[i]())); } catch (e) { result = ["rejected " + text(e)]; }
    await tick(); // a rejection that nothing handled ends the program here
    console.log(d, "|", o, "|", i, "|", result.join(" "), "|", log.join(" "));
  }
}
main();
