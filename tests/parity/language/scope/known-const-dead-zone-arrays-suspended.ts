// A `const` array of known numbers is declared after a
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
const letters = ["a", "b"];
function* generatorElement(op: number): Generator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      const SIZES = [1, 20];
      result = SIZES[1];
      yield "wait";
      result = SIZES[1];
      break;
    default:
      yield "wait";
      result = SIZES[1];
  }
  yield result;
}
function* generatorIndex(op: number): Generator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      const SIZES = [1, 20];
      result = letters[SIZES[0]];
      yield "wait";
      result = letters[SIZES[0]];
      break;
    default:
      yield "wait";
      result = letters[SIZES[0]];
  }
  yield result;
}
function* generatorLoop(op: number): Generator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      const SIZES = [1, 20];
      result = 0;
      for (let i = 0; i < 4; i++) {
        yield "wait";
        result += SIZES[1];
      }
      yield "wait";
      result = 0;
      for (let i = 0; i < 4; i++) {
        yield "wait";
        result += SIZES[1];
      }
      break;
    default:
      yield "wait";
      result = 0;
      for (let i = 0; i < 4; i++) {
        yield "wait";
        result += SIZES[1];
      }
  }
  yield result;
}
async function asyncElement(op: number): Promise<unknown> {
  let result: any;
  switch (op) {
    case 0:
      await null;
      const SIZES = [1, 20];
      result = SIZES[1];
      await null;
      result = SIZES[1];
      break;
    default:
      await null;
      result = SIZES[1];
  }
  return result;
}
async function asyncIndex(op: number): Promise<unknown> {
  let result: any;
  switch (op) {
    case 0:
      await null;
      const SIZES = [1, 20];
      result = letters[SIZES[0]];
      await null;
      result = letters[SIZES[0]];
      break;
    default:
      await null;
      result = letters[SIZES[0]];
  }
  return result;
}
async function asyncLoop(op: number): Promise<unknown> {
  let result: any;
  switch (op) {
    case 0:
      await null;
      const SIZES = [1, 20];
      result = 0;
      for (let i = 0; i < 4; i++) {
        await null;
        result += SIZES[1];
      }
      await null;
      result = 0;
      for (let i = 0; i < 4; i++) {
        await null;
        result += SIZES[1];
      }
      break;
    default:
      await null;
      result = 0;
      for (let i = 0; i < 4; i++) {
        await null;
        result += SIZES[1];
      }
  }
  return result;
}
async function* asyncGeneratorElement(op: number): AsyncGenerator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const SIZES = [1, 20];
      result = SIZES[1];
      yield "wait";
      await null;
      result = SIZES[1];
      break;
    default:
      yield "wait";
      await null;
      result = SIZES[1];
  }
  yield result;
}
async function* asyncGeneratorIndex(op: number): AsyncGenerator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const SIZES = [1, 20];
      result = letters[SIZES[0]];
      yield "wait";
      await null;
      result = letters[SIZES[0]];
      break;
    default:
      yield "wait";
      await null;
      result = letters[SIZES[0]];
  }
  yield result;
}
async function* asyncGeneratorLoop(op: number): AsyncGenerator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const SIZES = [1, 20];
      result = 0;
      for (let i = 0; i < 4; i++) {
        yield "wait";
              await null;
        result += SIZES[1];
      }
      yield "wait";
      await null;
      result = 0;
      for (let i = 0; i < 4; i++) {
        yield "wait";
              await null;
        result += SIZES[1];
      }
      break;
    default:
      yield "wait";
      await null;
      result = 0;
      for (let i = 0; i < 4; i++) {
        yield "wait";
              await null;
        result += SIZES[1];
      }
  }
  yield result;
}
// A closure of the function reads the array before its declaration and after it.
const read = (run: () => unknown): string => {
  try {
    return String(run());
  } catch (error) {
    return (error as Error).name;
  }
};
function* generatorClosure(): Generator<unknown> {
  const first = () => SIZES[0];
  const early = read(first);
  yield "wait";
  const waited = `${read(first)} ${read(hoisted)}`;
  const SIZES = [1, 20];
  const declared = `${read(first)} ${read(hoisted)}`;
  yield "wait";
  yield `${early} ${waited} ${declared} ${read(first)} ${read(hoisted)}`;
  function hoisted(): number {
    return SIZES[1];
  }
}
function* generatorClosureWithoutWait(): Generator<unknown> {
  const first = () => SIZES[0];
  const early = `${read(first)} ${read(hoisted)}`;
  const SIZES = [1, 20];
  yield `${early} ${read(first)} ${read(hoisted)}`;
  function hoisted(): number {
    return SIZES[1];
  }
}
async function asyncClosure(): Promise<unknown> {
  const first = () => SIZES[0];
  const early = read(first);
  await null;
  const waited = `${read(first)} ${read(hoisted)}`;
  const SIZES = [1, 20];
  const declared = `${read(first)} ${read(hoisted)}`;
  await null;
  return `${early} ${waited} ${declared} ${read(first)} ${read(hoisted)}`;
  function hoisted(): number {
    return SIZES[1];
  }
}
async function asyncClosureWithoutWait(): Promise<unknown> {
  const first = () => SIZES[0];
  const early = `${read(first)} ${read(hoisted)}`;
  const SIZES = [1, 20];
  return `${early} ${read(first)} ${read(hoisted)}`;
  function hoisted(): number {
    return SIZES[1];
  }
}
async function* asyncGeneratorClosure(): AsyncGenerator<unknown> {
  const first = () => SIZES[0];
  const early = read(first);
  yield "wait";
  await null;
  const waited = `${read(first)} ${read(hoisted)}`;
  const SIZES = [1, 20];
  const declared = `${read(first)} ${read(hoisted)}`;
  yield "wait";
  await null;
  yield `${early} ${waited} ${declared} ${read(first)} ${read(hoisted)}`;
  function hoisted(): number {
    return SIZES[1];
  }
}
async function* asyncGeneratorClosureWithoutWait(): AsyncGenerator<unknown> {
  const first = () => SIZES[0];
  const early = `${read(first)} ${read(hoisted)}`;
  const SIZES = [1, 20];
  yield `${early} ${read(first)} ${read(hoisted)}`;
  function hoisted(): number {
    return SIZES[1];
  }
}
async function main(): Promise<void> {
  await attempt("generatorElement 0", () => generatorElement(0));
  await attempt("generatorIndex 0", () => generatorIndex(0));
  await attempt("generatorLoop 0", () => generatorLoop(0));
  await attempt("asyncElement 0", () => asyncElement(0));
  await attempt("asyncIndex 0", () => asyncIndex(0));
  await attempt("asyncLoop 0", () => asyncLoop(0));
  await attempt("asyncGeneratorElement 0", () => asyncGeneratorElement(0));
  await attempt("asyncGeneratorIndex 0", () => asyncGeneratorIndex(0));
  await attempt("asyncGeneratorLoop 0", () => asyncGeneratorLoop(0));
  await attempt("asyncElement 1", () => asyncElement(1));
  await attempt("asyncIndex 1", () => asyncIndex(1));
  await attempt("asyncLoop 1", () => asyncLoop(1));
  await attempt("asyncGeneratorElement 1", () => asyncGeneratorElement(1));
  await attempt("asyncGeneratorIndex 1", () => asyncGeneratorIndex(1));
  await attempt("asyncGeneratorLoop 1", () => asyncGeneratorLoop(1));
  await attempt("generatorClosure", generatorClosure);
  await attempt("generatorClosureWithoutWait", generatorClosureWithoutWait);
  await attempt("asyncClosure", asyncClosure);
  await attempt("asyncClosureWithoutWait", asyncClosureWithoutWait);
  await attempt("asyncGeneratorClosure", asyncGeneratorClosure);
  await attempt("asyncGeneratorClosureWithoutWait", asyncGeneratorClosureWithoutWait);
}
main();
export {};
