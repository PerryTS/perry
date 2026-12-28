// A `const` that holds a known function is declared after a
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
function add(a: any, b: any): string {
  return `${a}${b}`;
}
function tag(parts: any, value: any): string {
  return parts.join(value);
}
const pair: any = [1, 2];
function* generatorCall(op: number): Generator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      const f = add;
      result = f(op, 2);
      yield "wait";
      result = f(op, 2);
      break;
    default:
      yield "wait";
      result = f(op, 2);
  }
  yield result;
}
function* generatorTag(op: number): Generator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      const f = tag;
      result = f`x${op}y`;
      yield "wait";
      result = f`x${op}y`;
      break;
    default:
      yield "wait";
      result = f`x${op}y`;
  }
  yield result;
}
function* generatorSpread(op: number): Generator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      const f = add;
      result = f(...pair);
      yield "wait";
      result = f(...pair);
      break;
    default:
      yield "wait";
      result = f(...pair);
  }
  yield result;
}
async function asyncCall(op: number): Promise<unknown> {
  let result: any;
  switch (op) {
    case 0:
      await null;
      const f = add;
      result = f(op, 2);
      await null;
      result = f(op, 2);
      break;
    default:
      await null;
      result = f(op, 2);
  }
  return result;
}
async function asyncTag(op: number): Promise<unknown> {
  let result: any;
  switch (op) {
    case 0:
      await null;
      const f = tag;
      result = f`x${op}y`;
      await null;
      result = f`x${op}y`;
      break;
    default:
      await null;
      result = f`x${op}y`;
  }
  return result;
}
async function asyncSpread(op: number): Promise<unknown> {
  let result: any;
  switch (op) {
    case 0:
      await null;
      const f = add;
      result = f(...pair);
      await null;
      result = f(...pair);
      break;
    default:
      await null;
      result = f(...pair);
  }
  return result;
}
async function* asyncGeneratorCall(op: number): AsyncGenerator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const f = add;
      result = f(op, 2);
      yield "wait";
      await null;
      result = f(op, 2);
      break;
    default:
      yield "wait";
      await null;
      result = f(op, 2);
  }
  yield result;
}
async function* asyncGeneratorTag(op: number): AsyncGenerator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const f = tag;
      result = f`x${op}y`;
      yield "wait";
      await null;
      result = f`x${op}y`;
      break;
    default:
      yield "wait";
      await null;
      result = f`x${op}y`;
  }
  yield result;
}
async function* asyncGeneratorSpread(op: number): AsyncGenerator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const f = add;
      result = f(...pair);
      yield "wait";
      await null;
      result = f(...pair);
      break;
    default:
      yield "wait";
      await null;
      result = f(...pair);
  }
  yield result;
}
async function main(): Promise<void> {
  await attempt("generatorCall 0", () => generatorCall(0));
  await attempt("generatorTag 0", () => generatorTag(0));
  await attempt("generatorSpread 0", () => generatorSpread(0));
  await attempt("asyncCall 0", () => asyncCall(0));
  await attempt("asyncTag 0", () => asyncTag(0));
  await attempt("asyncSpread 0", () => asyncSpread(0));
  await attempt("asyncGeneratorCall 0", () => asyncGeneratorCall(0));
  await attempt("asyncGeneratorTag 0", () => asyncGeneratorTag(0));
  await attempt("asyncGeneratorSpread 0", () => asyncGeneratorSpread(0));
  await attempt("asyncCall 1", () => asyncCall(1));
  await attempt("asyncTag 1", () => asyncTag(1));
  await attempt("asyncSpread 1", () => asyncSpread(1));
  await attempt("asyncGeneratorCall 1", () => asyncGeneratorCall(1));
  await attempt("asyncGeneratorTag 1", () => asyncGeneratorTag(1));
  await attempt("asyncGeneratorSpread 1", () => asyncGeneratorSpread(1));
}
main();
export {};
