// return, throw, break and continue through try/catch/finally around an await,
// in functions, closures and methods.
const log: string[] = [];
const later = <T>(v: T) => new Promise<T>((r) => setTimeout(r, 0, v));
const fail = (m: string) => new Promise<never>((_, j) => queueMicrotask(() => j(new Error(m))));

async function shapes(kind: number, wait: () => any): Promise<any> {
  try {
    log.push("in" + kind);
    const got = await wait();
    if (kind === 0) return got;
    if (kind === 1) throw new Error("own");
    if (kind === 2) return await fail("inner");
  } catch (e: any) {
    log.push("catch " + e.message);
    await wait();
    if (kind === 1) return "from catch";
    throw new TypeError("again " + e.message);
  } finally {
    log.push("finally" + kind);
    await wait();
    if (kind === 3) return "from finally";
    log.push("end" + kind);
  }
  return "after";
}

async function loops(wait: () => any) {
  const seen: any[] = [];
  outer: for (let i = 0; i < 5; i++) {
    for (const j of [0, 1, 2, 3]) {
      try {
        await wait();
        if (j === 1) continue;
        if (i === 1) continue outer;
        if (i === 3) break outer;
        if (j === 3) break;
        seen.push([i, j]);
      } finally {
        await wait();
        seen.push("f" + i + j);
      }
    }
  }
  let k = 0;
  do {
    await wait();
    if (k === 2) continue;
    seen.push("k" + k);
  } while (++k < 4);
  while (true) {
    if ((await wait(), k-- < 2)) break;
  }
  switch (await later(2)) {
    case 1: seen.push("one");
    case 2: seen.push("two"); await wait();
    case 3: seen.push("three"); break;
    default: seen.push("none");
  }
  return JSON.stringify(seen) + k;
}

const waits: [string, () => any][] = [
  ["null", () => null],
  ["settled", () => Promise.resolve(1)],
  ["pending", () => later(1)],
  ["async", async () => { await null; return 1; }],
  ["thenable", () => ({ then(f: any) { f(1); } })],
];
for (const [name, wait] of waits) {
  for (let kind = 0; kind < 5; kind++) {
    log.push(name + kind + " " + (await shapes(kind, wait).then(String, (e) => "R " + e)));
  }
  log.push(await loops(wait));
}

const arrow = async (n: number): Promise<number> => (n ? (await null, n + (await arrow(n - 1))) : 0);
log.push("arrow " + (await arrow(30)));
const obj = {
  base: 5,
  async add(n: number) { const self = this; await null; return self.base + this.base + n; },
};
log.push("method " + (await obj.add(1)));

// What a function settles with: a primitive, a promise, a thenable.
const settle: [string, () => any][] = [
  ["undefined", async () => { await null; }],
  ["number", async () => { await null; return -0; }],
  ["nan", async () => { await null; return NaN; }],
  ["object", async () => { await null; return { a: 1 }; }],
  ["promise", async () => { await null; return later("p"); }],
  ["rejected", async () => { await null; return Promise.reject("rj"); }],
  ["thenable", async () => { await null; return { then(f: any) { f("th"); } }; }],
  ["throws then", async () => { await null; return { get then(): any { throw "tt"; } }; }],
];
for (const [name, f] of settle) {
  const shown = await f().then(
    (v: any) => (Object.is(v, -0) ? "-0" : JSON.stringify(v) + typeof v),
    (e: any) => "R " + (e instanceof Error ? e.name : e),
  );
  log.push(name + " " + shown);
}

async function named() { await null; await later(0); throw new RangeError("late"); }
try { await named(); } catch (e: any) { log.push(e.name + " " + /^RangeError: late\n/.test(e.stack)); }
console.log(log.join("\n"));
