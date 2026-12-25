// A `var` pattern binds each name right after its iterator step. When a later
// step throws, the names before it keep their new values.

type Step = () => { value?: unknown; done?: boolean };
function iterable(steps: Step[], close: () => object = () => ({})): any {
  return {
    [Symbol.iterator]() {
      let at = 0;
      return { next: () => steps[at++](), return: close };
    },
  };
}
const fail = (what: string) => (): never => {
  throw new Error(what);
};
const give = (value: unknown) => () => ({ value, done: false });

function bind(source: any): string {
  var x: any = "x";
  var y: any = "y";
  try {
    var [x, y] = source;
  } catch (error) {
    return `${x} ${y} ${(error as Error).message}`;
  }
  return `${x} ${y}`;
}
console.log(bind(iterable([fail("next")])));
console.log(bind(iterable([give(1), fail("next")])));
console.log(bind(iterable([give(1), give(2)], fail("return"))));
console.log(bind(iterable([give(1), () => ({ get value() { return fail("value")(); } })])));
console.log(bind([1, 2]));
console.log(bind([1]));
console.log(bind("ab"));

// The next round of a loop reads the names of the last one.
function rounds(sources: any[]): string {
  const seen: string[] = [];
  for (const source of sources) {
    try {
      seen.push(`${p}:${q}`);
      var [p, q]: any = source;
    } catch {
      seen.push("caught");
    }
  }
  return `${seen.join(" ")} ${p}:${q}`;
}
console.log(rounds([[1, 2], iterable([give("a"), fail("next")]), [3, 4], [5]]));

// A repeated name keeps the last value, or the last one before the throw.
function repeated(source: any): unknown {
  try {
    var [n, n]: any = source;
  } catch {}
  return n;
}
console.log(repeated([1, 2]), repeated(iterable([give("first"), fail("next")])));

function* generator(source: any): Generator<unknown> {
  try {
    var [g, h]: any = source;
  } catch {}
  yield g;
  yield h;
}
console.log([...generator([1, 2])].join(), [...generator(iterable([give("g"), fail("next")]))].join());

async function later(source: any): Promise<string> {
  await 0;
  try {
    var [m, n]: any = await source;
  } catch {}
  await 0;
  return `${m} ${n}`;
}
later(iterable([give("m"), fail("next")])).then(console.log);
later([1, 2]).then(console.log);
