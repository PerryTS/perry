// A `const` of a `switch` case keeps its value while the function waits at a
// `yield` or an `await`: a use after the wait does not throw. A use in another
// case, where the declaration did not run, throws after a wait too. These hold
// several constants at once, in a closure of the program too.
const attempt = async (name: string, run: () => unknown): Promise<void> => {
  try {
    console.log(name, String(await run()));
  } catch (error) {
    console.log(name, (error as Error).name, (error as Error).message);
  }
};
const collect = async (values: any): Promise<string> => {
  const seen: unknown[] = [];
  for await (const value of values) seen.push(value);
  return seen.join(" ");
};
function add(a: number, b: number): number {
  return a + b;
}
const numbers = new Float64Array(64).fill(3);

function* generatorShared(op: number): Generator<unknown> {
  const target: any = {};
  let result = 0;
  switch (op) {
    case 0:
      target.held = () => [KEY, SIZES[0], f(1, 1), WIDTH].join();
      const KEY = "name";
      const SIZES = [10, 20];
      const f = add;
      const WIDTH = 8;
      yield "wait";
      target[KEY] = SIZES[1];
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      result = f(result, 2);
      break;
    default:
      yield "wait";
      target[KEY] = SIZES[1];
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      result = f(result, 2);
  }
  yield `${JSON.stringify(target)} ${result} ${target.held()}`;
}
async function asyncShared(op: number): Promise<unknown> {
  const target: any = {};
  let result = 0;
  switch (op) {
    case 0:
      target.held = () => [KEY, SIZES[0], f(1, 1), WIDTH].join();
      const KEY = "name";
      const SIZES = [10, 20];
      const f = add;
      const WIDTH = 8;
      await null;
      target[KEY] = SIZES[1];
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      result = f(result, 2);
      break;
    default:
      await null;
      target[KEY] = SIZES[1];
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      result = f(result, 2);
  }
  return `${JSON.stringify(target)} ${result} ${target.held()}`;
}
async function* asyncGeneratorShared(op: number): AsyncGenerator<unknown> {
  const target: any = {};
  let result = 0;
  switch (op) {
    case 0:
      target.held = () => [KEY, SIZES[0], f(1, 1), WIDTH].join();
      const KEY = "name";
      const SIZES = [10, 20];
      const f = add;
      const WIDTH = 8;
      yield "wait";
      await null;
      target[KEY] = SIZES[1];
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      result = f(result, 2);
      break;
    default:
      yield "wait";
      await null;
      target[KEY] = SIZES[1];
      for (let i = 0; i < 8; i++) {
        for (let j = 0; j < WIDTH; j++) {
          result += numbers[i * 8 + j];
        }
      }
      result = f(result, 2);
  }
  yield `${JSON.stringify(target)} ${result} ${target.held()}`;
}
async function options(op: number): Promise<unknown> {
  switch (op) {
    case 0:
      const INIT = { accept: "text/plain" };
      await null;
      return new Headers(INIT).get("accept");
    default:
      await null;
      return new Headers(INIT).get("accept");
  }
}
// A `switch` that runs to its end between two waits has a dead zone each time.
async function betweenWaits(ops: number[]): Promise<string> {
  const results: string[] = [];
  for (const op of ops) {
    await null;
    try {
      switch (op) {
        case 0:
          const SIZES = [10, 20];
          results.push(String(SIZES[0]));
          break;
        default:
          results.push(String(SIZES[1]));
      }
    } catch (error) {
      results.push((error as Error).name);
    }
  }
  return results.join(" ");
}

await attempt("generatorShared 0", () => collect(generatorShared(0)));
for (const op of [0, 1]) {
  await attempt(`options ${op}`, () => options(op));
  await attempt(`asyncShared ${op}`, () => asyncShared(op));
  await attempt(`asyncGeneratorShared ${op}`, () => collect(asyncGeneratorShared(op)));
}
await attempt("between waits", () => betweenWaits([0, 1, 0, 1]));
export {};
