// Neither the target's elements nor its length describe the iteration.
let reads = 0;
function iterable(target: any, items: any[]): any {
  return new Proxy(target, {
    get(t, key, receiver) {
      if (key !== Symbol.iterator) return Reflect.get(t, key, receiver);
      reads++;
      return function* () { yield items[0]; yield items[1]; };
    },
  });
}

function check(label: string, run: () => any) {
  reads = 0;
  try {
    console.log(label, run(), reads);
  } catch (e: any) {
    console.log(label, e.name, reads);
  }
}

const key = {};
function exercise(target: any) {
  const values = iterable(target, [3, 5]);
  const entries = iterable(target, [[key, 7], ["x", 8]]);
  const objects = iterable(target, [key, {}]);
  const pairs = iterable(target, [[key, 9], [{}, 10]]);
  check("Array.from", () => Array.from(values).join());
  check("Set", () => new Set(values).size);
  check("Map", () => new Map(entries).get(key));
  check("WeakSet", () => new WeakSet(objects).has(key));
  check("WeakMap", () => new WeakMap(pairs).get(key));
  check("fromEntries", () => Object.fromEntries(entries).x);
  check("AggregateError", () => new AggregateError(values).errors.join());
  check("spread", () => [...values].join());
  check("call", () => Math.max(...values));
  check("for-of", () => {
    let total = 0;
    for (const n of values) total += n;
    return total;
  });
  check("destructure", () => {
    const [a, b] = values;
    return a + b;
  });
  function* delegate() { yield* values; }
  check("yield*", () => [...delegate()].join());
  check("TypedArray.from", () => Uint8Array.from(values).join());
  check("Iterator.from", () => Iterator.from(values).next().value);
}

exercise({});
exercise([99]);
