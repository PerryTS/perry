// The map function, an element accessor and a sync iterator's method accessor
// of `Array.fromAsync` allocate freely between two steps.
function work(): number {
  let rows = 0;
  for (let i = 0; i < 25; i++) {
    const batch: object[] = [];
    for (let j = 0; j < 20000; j++) batch.push({ j });
    rows += batch.length;
  }
  return rows;
}

console.log(await Array.fromAsync([1, 2, 3], (value) => value + work()));

const receiver = { base: 10 };
console.log(
  await Array.fromAsync(
    [Promise.resolve(1), 2],
    async function (this: { base: number }, value: number, index: number) {
      work();
      return { sum: this.base + value, index };
    },
    receiver,
  ),
);

const thenable = {
  get then() {
    work();
    return (resolve: (value: string) => void) => resolve("adopted");
  },
};
console.log(await Array.fromAsync([thenable, "plain"]));

try {
  await Array.fromAsync([1], () => {
    throw new Error("map after " + work());
  });
} catch (error) {
  console.log((error as Error).message);
}

const closed: unknown[] = [];
const source = {
  [Symbol.iterator]() {
    let next = 0;
    return {
      next: () => ({ value: { n: next++ }, done: next > 3 }),
      get return() {
        work();
        return () => {
          closed.push("return");
          return {};
        };
      },
    };
  },
};
async function* relay() {
  yield* source as unknown as Iterable<{ n: number }>;
}
for await (const value of relay()) {
  console.log("relay", value.n);
  if (value.n === 1) break;
}
console.log(closed);
