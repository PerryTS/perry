// The known bound or function of a loop is declared after a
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
function double(value: number): number {
  return value * 2;
}
const numbers = new Float64Array(64).fill(3);
const out = new Float64Array(64);
const make = (): { x: number }[] => Array.from({ length: 64 }, () => ({ x: -1 }));
function* generatorNestedBound(op: number): Generator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      const WIDTH = 8;
      result = 0;
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      yield "wait";
      result = 0;
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      break;
    default:
      yield "wait";
      result = 0;
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
  }
  yield result;
}
function* generatorOuterBound(op: number): Generator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      const ROUNDS = 5;
      {
        const items = make();
        for (let round = 0; round < ROUNDS; round++) {
          for (let i = 0; i < 64; i++) {
            const item = items[i];
            item.x = round + i;
          }
        }
        result = items[63].x;
      }
      yield "wait";
      {
        const items = make();
        for (let round = 0; round < ROUNDS; round++) {
          for (let i = 0; i < 64; i++) {
            const item = items[i];
            item.x = round + i;
          }
        }
        result = items[63].x;
      }
      break;
    default:
      yield "wait";
      {
        const items = make();
        for (let round = 0; round < ROUNDS; round++) {
          for (let i = 0; i < 64; i++) {
            const item = items[i];
            item.x = round + i;
          }
        }
        result = items[63].x;
      }
  }
  yield result;
}
function* generatorCallee(op: number): Generator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      const f = double;
      for (let i = 0; i < 64; i++) {
        out[i] = f(numbers[i]);
      }
      result = out[63];
      yield "wait";
      for (let i = 0; i < 64; i++) {
        out[i] = f(numbers[i]);
      }
      result = out[63];
      break;
    default:
      yield "wait";
      for (let i = 0; i < 64; i++) {
        out[i] = f(numbers[i]);
      }
      result = out[63];
  }
  yield result;
}
function* generatorWaitInside(op: number): Generator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      const WIDTH = 8;
      result = 0;
      for (let i = 0; i < 3; i++) {
        yield "wait";
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      yield "wait";
      result = 0;
      for (let i = 0; i < 3; i++) {
        yield "wait";
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      break;
    default:
      yield "wait";
      result = 0;
      for (let i = 0; i < 3; i++) {
        yield "wait";
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
  }
  yield result;
}
async function asyncNestedBound(op: number): Promise<unknown> {
  let result: any;
  switch (op) {
    case 0:
      await null;
      const WIDTH = 8;
      result = 0;
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      await null;
      result = 0;
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      break;
    default:
      await null;
      result = 0;
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
  }
  return result;
}
async function asyncOuterBound(op: number): Promise<unknown> {
  let result: any;
  switch (op) {
    case 0:
      await null;
      const ROUNDS = 5;
      {
        const items = make();
        for (let round = 0; round < ROUNDS; round++) {
          for (let i = 0; i < 64; i++) {
            const item = items[i];
            item.x = round + i;
          }
        }
        result = items[63].x;
      }
      await null;
      {
        const items = make();
        for (let round = 0; round < ROUNDS; round++) {
          for (let i = 0; i < 64; i++) {
            const item = items[i];
            item.x = round + i;
          }
        }
        result = items[63].x;
      }
      break;
    default:
      await null;
      {
        const items = make();
        for (let round = 0; round < ROUNDS; round++) {
          for (let i = 0; i < 64; i++) {
            const item = items[i];
            item.x = round + i;
          }
        }
        result = items[63].x;
      }
  }
  return result;
}
async function asyncCallee(op: number): Promise<unknown> {
  let result: any;
  switch (op) {
    case 0:
      await null;
      const f = double;
      for (let i = 0; i < 64; i++) {
        out[i] = f(numbers[i]);
      }
      result = out[63];
      await null;
      for (let i = 0; i < 64; i++) {
        out[i] = f(numbers[i]);
      }
      result = out[63];
      break;
    default:
      await null;
      for (let i = 0; i < 64; i++) {
        out[i] = f(numbers[i]);
      }
      result = out[63];
  }
  return result;
}
async function asyncWaitInside(op: number): Promise<unknown> {
  let result: any;
  switch (op) {
    case 0:
      await null;
      const WIDTH = 8;
      result = 0;
      for (let i = 0; i < 3; i++) {
        await null;
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      await null;
      result = 0;
      for (let i = 0; i < 3; i++) {
        await null;
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      break;
    default:
      await null;
      result = 0;
      for (let i = 0; i < 3; i++) {
        await null;
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
  }
  return result;
}
async function* asyncGeneratorNestedBound(op: number): AsyncGenerator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const WIDTH = 8;
      result = 0;
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      yield "wait";
      await null;
      result = 0;
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      break;
    default:
      yield "wait";
      await null;
      result = 0;
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
  }
  yield result;
}
async function* asyncGeneratorOuterBound(op: number): AsyncGenerator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const ROUNDS = 5;
      {
        const items = make();
        for (let round = 0; round < ROUNDS; round++) {
          for (let i = 0; i < 64; i++) {
            const item = items[i];
            item.x = round + i;
          }
        }
        result = items[63].x;
      }
      yield "wait";
      await null;
      {
        const items = make();
        for (let round = 0; round < ROUNDS; round++) {
          for (let i = 0; i < 64; i++) {
            const item = items[i];
            item.x = round + i;
          }
        }
        result = items[63].x;
      }
      break;
    default:
      yield "wait";
      await null;
      {
        const items = make();
        for (let round = 0; round < ROUNDS; round++) {
          for (let i = 0; i < 64; i++) {
            const item = items[i];
            item.x = round + i;
          }
        }
        result = items[63].x;
      }
  }
  yield result;
}
async function* asyncGeneratorCallee(op: number): AsyncGenerator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const f = double;
      for (let i = 0; i < 64; i++) {
        out[i] = f(numbers[i]);
      }
      result = out[63];
      yield "wait";
      await null;
      for (let i = 0; i < 64; i++) {
        out[i] = f(numbers[i]);
      }
      result = out[63];
      break;
    default:
      yield "wait";
      await null;
      for (let i = 0; i < 64; i++) {
        out[i] = f(numbers[i]);
      }
      result = out[63];
  }
  yield result;
}
async function* asyncGeneratorWaitInside(op: number): AsyncGenerator<unknown> {
  let result: any;
  switch (op) {
    case 0:
      yield "wait";
      await null;
      const WIDTH = 8;
      result = 0;
      for (let i = 0; i < 3; i++) {
        yield "wait";
              await null;
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      yield "wait";
      await null;
      result = 0;
      for (let i = 0; i < 3; i++) {
        yield "wait";
              await null;
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      break;
    default:
      yield "wait";
      await null;
      result = 0;
      for (let i = 0; i < 3; i++) {
        yield "wait";
              await null;
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
  }
  yield result;
}
async function main(): Promise<void> {
  await attempt("generatorNestedBound 0", () => generatorNestedBound(0));
  await attempt("generatorOuterBound 0", () => generatorOuterBound(0));
  await attempt("generatorCallee 0", () => generatorCallee(0));
  await attempt("generatorWaitInside 0", () => generatorWaitInside(0));
  await attempt("asyncNestedBound 0", () => asyncNestedBound(0));
  await attempt("asyncOuterBound 0", () => asyncOuterBound(0));
  await attempt("asyncCallee 0", () => asyncCallee(0));
  await attempt("asyncWaitInside 0", () => asyncWaitInside(0));
  await attempt("asyncGeneratorNestedBound 0", () => asyncGeneratorNestedBound(0));
  await attempt("asyncGeneratorOuterBound 0", () => asyncGeneratorOuterBound(0));
  await attempt("asyncGeneratorCallee 0", () => asyncGeneratorCallee(0));
  await attempt("asyncGeneratorWaitInside 0", () => asyncGeneratorWaitInside(0));
  await attempt("asyncNestedBound 1", () => asyncNestedBound(1));
  await attempt("asyncOuterBound 1", () => asyncOuterBound(1));
  await attempt("asyncWaitInside 1", () => asyncWaitInside(1));
  await attempt("asyncGeneratorNestedBound 1", () => asyncGeneratorNestedBound(1));
  await attempt("asyncGeneratorOuterBound 1", () => asyncGeneratorOuterBound(1));
  await attempt("asyncGeneratorWaitInside 1", () => asyncGeneratorWaitInside(1));
}
main();
export {};
