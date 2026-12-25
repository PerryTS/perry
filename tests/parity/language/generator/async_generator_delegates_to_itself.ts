// #18151: an async generator that delegates to itself, directly, through a
// second generator or with `for await`, and levels of delegation without
// recursion. The compile has to end, and the values have to come in order.
async function* down(n: number): AsyncGenerator<number> {
  yield n;
  if (n > 0) yield* down(n - 1);
}

async function* even(n: number): AsyncGenerator<string> {
  yield `even ${n}`;
  if (n > 0) yield* odd(n - 1);
}
async function* odd(n: number): AsyncGenerator<string> {
  yield `odd ${n}`;
  if (n > 0) yield* even(n - 1);
}

type Tree = { value: number; kids: Tree[] };
async function* walk(tree: Tree): AsyncGenerator<number> {
  for (const kid of tree.kids) for await (const v of walk(kid)) yield v;
  yield tree.value;
}

async function* one(n: number): AsyncGenerator<number> {
  const sent: any = yield n;
  if (sent) console.log("sent", sent);
}
async function* two(n: number): AsyncGenerator<number> {
  yield* one(n);
  yield* one(n + 1);
}
async function* four(n: number): AsyncGenerator<number> {
  yield* two(n);
  yield* two(n + 2);
}

async function* failing(n: number): AsyncGenerator<number> {
  try {
    if (n === 0) throw new Error("bottom");
    yield n;
    yield* failing(n - 1);
  } finally {
    console.log("closed", n);
  }
}

async function collect<T>(source: AsyncIterable<T>): Promise<string> {
  const out: T[] = [];
  for await (const v of source) out.push(v);
  return out.join(",");
}

const leaf = (value: number): Tree => ({ value, kids: [] });

console.log(await collect(down(3)));
console.log(await collect(even(3)));
console.log(await collect(walk({ value: 4, kids: [{ value: 3, kids: [leaf(1), leaf(2)] }, leaf(5)] })));
console.log(await collect(four(0)));

const it: any = four(7);
await it.next();
console.log(await it.next("x"));
console.log(await it.return("early"), await it.next());

await collect(failing(2)).catch((e) => console.log(e.message));
