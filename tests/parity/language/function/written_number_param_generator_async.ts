// A parameter written across `yield` and `await`: its value lives in the
// suspended frame between resumptions.
function* countdown(n: number, step: number) {
  while (n > 0) {
    yield n;
    n -= step;
    step++;
  }
  return n;
}
console.log([...countdown(10, 1)].join(","), [...countdown(2.5, 1)].join(","));

function* echo(v: number) {
  for (let i = 0; i < 3; i++) {
    const got: any = yield v;
    v = v + (got ?? 0);
    v++;
  }
  return v;
}
const it = echo(1);
console.log(it.next().value, it.next(10).value, it.next(0.5).value, it.next().value, it.next().done);

async function settle(v: number, rounds: number): Promise<number> {
  while (rounds > 0) {
    v = (await Promise.resolve(v)) * 2;
    rounds--;
    await null;
    v++;
  }
  return v;
}

const arrowAsync = async (v: number): Promise<number> => {
  v += await Promise.resolve(0.5);
  v++;
  return v;
};

async function* stream(from: number, to: number) {
  while (from < to) {
    yield from;
    from++;
    await null;
  }
}

class Worker {
  async run(v: number): Promise<number> {
    for (let i = 0; i < 3; i++) {
      await null;
      v += i;
    }
    return v;
  }
  *each(v: number) {
    while (v < 3) yield v++;
  }
}

async function main() {
  const out: number[] = [];
  for await (const v of stream(1, 4)) out.push(v);
  const w = new Worker();
  console.log(await settle(1, 3), await settle(0.25, 1), await arrowAsync(1), out.join(","));
  console.log(await w.run(1), [...w.each(0)].join(","));
  const both = await Promise.all([settle(2, 2), settle(3, 2)]);
  console.log(both.join(","));
}
main();
