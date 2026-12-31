// Closing an iterator helper calls `return` of the iterator below it. A result
// that is not an Object is a TypeError, and a Symbol is not an Object. With an
// error on its way already, that error is kept. A native object (Response,
// Blob, FormData, a stream) is an Object. The same test decides about an
// iterator that a helper opens and about the results of a sync iterator in
// `for await`, `yield*` of an async generator and Array.fromAsync.
function attempt(name: string, run: () => unknown) {
  try {
    console.log(name, String(run()));
  } catch (error) {
    console.log(name, "throws", (error as Error).name);
  }
}

const results: [string, unknown][] = [
  ["symbol", Symbol("closed")],
  ["registered symbol", Symbol.for("closed")],
  ["well-known symbol", Symbol.iterator],
  ["bigint", 1n],
  ["string", "closed"],
  ["null", null],
  ["undefined", undefined],
  ["object", {}],
  ["boxed symbol", Object(Symbol("closed"))],
  ["function", () => 1],
  ["proxy", new Proxy({}, {})],
  ["url", new URL("http://localhost/")],
  ["response", new Response("x")],
  ["request", new Request("http://localhost/")],
  ["blob", new Blob(["x"])],
  ["form data", new FormData()],
  ["transform stream", new TransformStream()],
  ["writable stream", new WritableStream()],
];

for (const [name, result] of results) {
  let closed = 0;
  const source: any = {
    __proto__: Iterator.prototype,
    next() { return { done: false, value: 1 }; },
    return() { closed++; return result; },
  };
  const iterable: any = { [Symbol.iterator]: () => source };
  const fail = () => { throw new RangeError("callback"); };

  attempt(name + ": take", () => source.take(0).next().done);
  attempt(name + ": map before next", () => source.map((x: number) => x).return().done);
  attempt(name + ": filter after next", () => {
    const helper = source.filter(() => true);
    helper.next();
    return helper.return().done;
  });
  attempt(name + ": flatMap", () => {
    const helper = [1].values().flatMap(() => iterable);
    helper.next();
    return helper.return().done;
  });
  attempt(name + ": concat", () => {
    const helper = (Iterator as any).concat(iterable);
    helper.next();
    return helper.return().done;
  });
  attempt(name + ": some", () => source.some(() => true));
  attempt(name + ": every", () => source.every(() => false));
  attempt(name + ": find", () => source.find(() => true));
  attempt(name + ": map throws", () => source.map(fail).next());
  attempt(name + ": forEach throws", () => source.forEach(fail));
  console.log(name + ": closed", closed);
}

// A native object that is the iterator itself, or the iterable.
for (const [name, make] of [
  ["response", () => new Response("x")],
  ["blob", () => new Blob(["x"])],
  ["url", () => new URL("http://localhost/")],
] as [string, () => any][]) {
  const open = () => {
    const iterator = make();
    let count = 0;
    iterator.next = () => ({ done: count++ > 1, value: count });
    return iterator;
  };
  const iterable: any = { [Symbol.iterator]: open };
  attempt(name + ": concat opens it", () => (Iterator as any).concat(iterable).toArray());
  attempt(name + ": flatMap opens it", () => [1].values().flatMap(() => iterable).toArray());
  attempt(name + ": from opens it", () => Iterator.from(iterable).toArray());
  attempt(name + ": from takes it", () => Iterator.from(open()).toArray());
  attempt(name + ": map of it", () =>
    Iterator.prototype.map.call(open(), (x: any) => x * 2).toArray());
  attempt(name + ": take of it", () => Iterator.prototype.take.call(open(), 1).toArray());
  attempt(name + ": reduce of it", () =>
    Iterator.prototype.reduce.call(open(), (a: any, b: any) => a + b));
  attempt(name + ": without next", () => (Iterator as any).concat({ [Symbol.iterator]: make }).next());
}
const form = new FormData();
form.append("a", "b");
attempt("form data: from", () => Iterator.from(form as any).toArray());
attempt("form data: concat", () => (Iterator as any).concat(form).toArray());
attempt("symbol: map of it", () => Iterator.prototype.map.call(Symbol() as any, (x) => x));
attempt("symbol: concat opens it", () => (Iterator as any).concat({ [Symbol.iterator]: () => Symbol() }).next());

async function attemptAsync(name: string, run: () => Promise<unknown>) {
  try {
    console.log(name, String(await run()));
  } catch (error) {
    console.log(name, "throws", (error as Error).name);
  }
}

async function main() {
  for (const [name, result] of results) {
    const closing: any = {
      [Symbol.iterator]: () => ({
        next() { return { done: false, value: 1 }; },
        return() { return result; },
      }),
    };
    const stepping: any = {
      [Symbol.iterator]() {
        let steps = 0;
        return { next() { return steps++ ? { done: true } : result; } };
      },
    };
    await attemptAsync(name + ": for await closes", async () => {
      for await (const _ of closing) break;
      return "closed";
    });
    await attemptAsync(name + ": async yield* closes", async () => {
      const generator = (async function* () { yield* closing; })();
      await generator.next();
      await generator.return(undefined);
      return "closed";
    });
    await attemptAsync(name + ": for await steps", async () => {
      let steps = 0;
      for await (const _ of stepping) steps++;
      return steps;
    });
    await attemptAsync(name + ": Array.fromAsync steps", async () =>
      (await (Array as any).fromAsync(stepping)).length);
  }
}
main();
