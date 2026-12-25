// #18151: async generators of one function that hold values of different types,
// advanced in turn. Each keeps its own values, whichever call site resumes it.
async function* one(v: any): any {
  const got = yield v;
  if (got !== undefined) yield [typeof got, got];
  yield typeof v;
}
async function* pair(a: any, b: any): any {
  yield* one(a);
  yield* one(b);
}
async function* conv(n: number, v: any): any {
  yield v;
  const more = await Promise.resolve(n > 0);
  if (more) yield* conv(n - 1, n % 2 ? "s" + n : { n });
}
function factory(kind: any) {
  return async function* self(d: number): any {
    yield kind;
    await null;
    if (d) yield* self(d - 1);
    yield kind + d;
  };
}
async function collect(source: any): Promise<string> {
  const out: any[] = [];
  for await (const x of source) out.push(x);
  return JSON.stringify(out);
}

const list: any[] = [];
for (const v of [1, "two", { three: 3 }, null, [5]]) list.push(one(v));
for (const g of list) console.log(await collect(g));

const make = (v: any) => one(v);
const a = make(1);
const b = make("b");
console.log(await b.next(), await a.next());
console.log(await a.next("x"), await b.next(4.5));
console.log(await a.next(), await b.next());

console.log(await collect(conv(4, 1.5)));
console.log(await collect(pair(1, "y")));
for (const kind of [1, "k", 2.5]) console.log(await collect(factory(kind)(2)));

const c = conv(2, "c");
const d = conv(3, 0.5);
for (let i = 0; i < 5; i++) console.log(await c.next(), await d.next());

const step = one({ z: 1 }).next;
console.log((await step.call(one("called"))).value);
