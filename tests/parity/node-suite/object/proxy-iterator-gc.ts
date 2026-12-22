// Allocate several MiB between entering a user callback and handing back
// the iterator method or settling the async disposal promise.
let reads = 0;
let checksum = 0;
function churn() {
  const garbage: any[] = [];
  for (let i = 0; i < 65536; i++) {
    garbage.push({ index: i, next: i + 1, pair: [i, i + 2] });
  }
  checksum += garbage[65535].pair[1];
}

function iterable(items: any[]): any {
  return new Proxy({}, {
    get(target, key, receiver) {
      if (key !== Symbol.iterator) return Reflect.get(target, key, receiver);
      reads++;
      churn();
      return items.values.bind(items);
    },
  });
}

async function* source() { yield 1; }

async function run() {
  const values = iterable([3, 5]);
  console.log("all", (await Promise.all(values)).join());
  const settled = await Promise.allSettled(values);
  console.log("settled", settled[0].status, settled[1].status);
  console.log("any", await Promise.any(values));
  console.log("race", await Promise.race(values));
  console.log("entries", Object.fromEntries(iterable([["x", 7]])).x);
  const key = {};
  const pairs = iterable([[key, 9]]);
  console.log("map", new Map(pairs).get(key));
  console.log("set", new Set(values).size);
  console.log("weak map", new WeakMap(pairs).get(key));
  console.log("weak set", new WeakSet(iterable([key])).has(key));
  let sum = 0;
  for (const n of values) sum += n;
  console.log("for-of", sum, reads);

  const iterator: any = source();
  iterator.return = function () {
    churn();
    return Promise.resolve({ done: true, value: 42 });
  };
  console.log("resolved", await iterator[Symbol.asyncDispose]());
  iterator.return = function () {
    churn();
    throw new RangeError("dispose");
  };
  try {
    await iterator[Symbol.asyncDispose]();
  } catch (e: any) {
    console.log("rejected", e.name, e.message);
  }
  console.log("checksum", checksum);
}
run();
