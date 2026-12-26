// The result destroyed during a read, and iterators that throw or are left early.
import { Readable } from "node:stream";

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const settled = (promise: Promise<any>) =>
  Promise.race([
    promise.then(JSON.stringify as any, (error) => error.code ?? error.message),
    wait(200).then(() => "still waits"),
  ]);
const later = async function* () {
  yield "a";
  await wait(10);
  yield "b";
};

for (const error of [new Error("destroyed"), undefined]) {
  const result = (Readable.from(later()) as any).map((x: string) => x);
  const all = settled(result.toArray());
  await wait(3);
  result.destroy(error);
  console.log("destroy", await all);
}

const throwing = (key: string) => ({
  [Symbol.asyncIterator]: () => ({
    next: async () =>
      Object.defineProperty({ done: false, value: 1 }, key, { get() { throw new Error(`bad ${key}`); } }),
  }),
});
for (const key of ["done", "value"]) {
  console.log("inner", await settled((Readable.from([1]) as any).flatMap(() => throwing(key)).toArray()));
  console.log("source", await settled((Readable.from(throwing(key)) as any).take(1).toArray()));
}

const log: string[] = [];
const nulls = (Readable.from([1]) as any).flatMap(async function* () {
  try {
    yield "a";
    yield null;
  } finally {
    log.push("finally");
  }
});
log.push(await settled(nulls.toArray()));
console.log("null", log);

// `return` is read once.
let reads = 0;
const inner = {
  [Symbol.asyncIterator]() { return this; },
  next: async () => ({ done: false, value: 1 }),
  get return() {
    const read = ++reads;
    return async () => {
      console.log("return of read", read);
      return { done: true, value: undefined };
    };
  },
};
for await (const _ of (Readable.from([1]) as any).flatMap(() => inner)) break;
await wait(2);
