// A `const` that holds a known key is declared after a
// `yield` or an `await` and keeps its value at the next one: no use after the declaration
// throws. Where the declaration did not run, a use throws after a wait too.
const attempt = async (name: string, run: () => any): Promise<void> => {
  try {
    const result = run();
    const seen: unknown[] = [];
    if (result[Symbol.iterator] || result[Symbol.asyncIterator]) {
      for await (const value of result) seen.push(value);
    } else {
      seen.push(await result);
    }
    console.log(name, seen.join(" "));
  } catch (error) {
    console.log(name, (error as Error).name, (error as Error).message);
  }
};
const same = (value: any): any => value;
function* generatorStore(op: number): Generator<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      yield "wait";
      const KEY = "name";
      target[KEY] = op;
      yield "wait";
      target[KEY] = op;
      break;
    default:
      yield "wait";
      target[KEY] = op;
  }
  yield target.name;
}
function* generatorAdd(op: number): Generator<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      yield "wait";
      const KEY = "name";
      target[KEY] += "!";
      yield "wait";
      target[KEY] += "!";
      break;
    default:
      yield "wait";
      target[KEY] += "!";
  }
  yield target.name;
}
function* generatorArrayPattern(op: number): Generator<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      yield "wait";
      const KEY = "name";
      [target[KEY]] = [op];
      yield "wait";
      [target[KEY]] = [op];
      break;
    default:
      yield "wait";
      [target[KEY]] = [op];
  }
  yield target.name;
}
function* generatorLoopHead(op: number): Generator<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      yield "wait";
      const KEY = "name";
      for (target[KEY] of [op]);
      yield "wait";
      for (target[KEY] of [op]);
      break;
    default:
      yield "wait";
      for (target[KEY] of [op]);
  }
  yield target.name;
}
function* generatorResult(op: number): Generator<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      yield "wait";
      const KEY = "name";
      target[KEY] = same(op);
      yield "wait";
      target[KEY] = same(op);
      break;
    default:
      yield "wait";
      target[KEY] = same(op);
  }
  yield target.name;
}
async function asyncStore(op: number): Promise<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      await null;
      const KEY = "name";
      target[KEY] = op;
      await null;
      target[KEY] = op;
      break;
    default:
      await null;
      target[KEY] = op;
  }
  return target.name;
}
async function asyncAdd(op: number): Promise<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      await null;
      const KEY = "name";
      target[KEY] += "!";
      await null;
      target[KEY] += "!";
      break;
    default:
      await null;
      target[KEY] += "!";
  }
  return target.name;
}
async function asyncArrayPattern(op: number): Promise<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      await null;
      const KEY = "name";
      [target[KEY]] = [op];
      await null;
      [target[KEY]] = [op];
      break;
    default:
      await null;
      [target[KEY]] = [op];
  }
  return target.name;
}
async function asyncLoopHead(op: number): Promise<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      await null;
      const KEY = "name";
      for (target[KEY] of [op]);
      await null;
      for (target[KEY] of [op]);
      break;
    default:
      await null;
      for (target[KEY] of [op]);
  }
  return target.name;
}
async function asyncResult(op: number): Promise<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      await null;
      const KEY = "name";
      target[KEY] = same(op);
      await null;
      target[KEY] = same(op);
      break;
    default:
      await null;
      target[KEY] = same(op);
  }
  return target.name;
}
async function* asyncGeneratorStore(op: number): AsyncGenerator<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const KEY = "name";
      target[KEY] = op;
      yield "wait";
      await null;
      target[KEY] = op;
      break;
    default:
      yield "wait";
      await null;
      target[KEY] = op;
  }
  yield target.name;
}
async function* asyncGeneratorAdd(op: number): AsyncGenerator<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const KEY = "name";
      target[KEY] += "!";
      yield "wait";
      await null;
      target[KEY] += "!";
      break;
    default:
      yield "wait";
      await null;
      target[KEY] += "!";
  }
  yield target.name;
}
async function* asyncGeneratorArrayPattern(op: number): AsyncGenerator<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const KEY = "name";
      [target[KEY]] = [op];
      yield "wait";
      await null;
      [target[KEY]] = [op];
      break;
    default:
      yield "wait";
      await null;
      [target[KEY]] = [op];
  }
  yield target.name;
}
async function* asyncGeneratorLoopHead(op: number): AsyncGenerator<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const KEY = "name";
      for (target[KEY] of [op]);
      yield "wait";
      await null;
      for (target[KEY] of [op]);
      break;
    default:
      yield "wait";
      await null;
      for (target[KEY] of [op]);
  }
  yield target.name;
}
async function* asyncGeneratorResult(op: number): AsyncGenerator<unknown> {
  const target: any = { name: "old" };
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const KEY = "name";
      target[KEY] = same(op);
      yield "wait";
      await null;
      target[KEY] = same(op);
      break;
    default:
      yield "wait";
      await null;
      target[KEY] = same(op);
  }
  yield target.name;
}
async function main(): Promise<void> {
  await attempt("generatorStore 0", () => generatorStore(0));
  await attempt("generatorAdd 0", () => generatorAdd(0));
  await attempt("generatorArrayPattern 0", () => generatorArrayPattern(0));
  await attempt("generatorLoopHead 0", () => generatorLoopHead(0));
  await attempt("generatorResult 0", () => generatorResult(0));
  await attempt("asyncStore 0", () => asyncStore(0));
  await attempt("asyncAdd 0", () => asyncAdd(0));
  await attempt("asyncArrayPattern 0", () => asyncArrayPattern(0));
  await attempt("asyncLoopHead 0", () => asyncLoopHead(0));
  await attempt("asyncResult 0", () => asyncResult(0));
  await attempt("asyncGeneratorStore 0", () => asyncGeneratorStore(0));
  await attempt("asyncGeneratorAdd 0", () => asyncGeneratorAdd(0));
  await attempt("asyncGeneratorArrayPattern 0", () => asyncGeneratorArrayPattern(0));
  await attempt("asyncGeneratorLoopHead 0", () => asyncGeneratorLoopHead(0));
  await attempt("asyncGeneratorResult 0", () => asyncGeneratorResult(0));
  await attempt("asyncStore 1", () => asyncStore(1));
  await attempt("asyncAdd 1", () => asyncAdd(1));
  await attempt("asyncArrayPattern 1", () => asyncArrayPattern(1));
  await attempt("asyncLoopHead 1", () => asyncLoopHead(1));
  await attempt("asyncResult 1", () => asyncResult(1));
  await attempt("asyncGeneratorStore 1", () => asyncGeneratorStore(1));
  await attempt("asyncGeneratorAdd 1", () => asyncGeneratorAdd(1));
  await attempt("asyncGeneratorArrayPattern 1", () => asyncGeneratorArrayPattern(1));
  await attempt("asyncGeneratorLoopHead 1", () => asyncGeneratorLoopHead(1));
  await attempt("asyncGeneratorResult 1", () => asyncGeneratorResult(1));
}
main();
export {};
