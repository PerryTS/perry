// `<TypedArray>.from(source, mapFn, thisArg)` called directly on each global
// constructor, with array, array-like and iterable sources (#16879).
function* gen(values: number[]) {
  yield* values;
}

const show = (ta: any) => `${ta.constructor.name}(${ta.length}) [${ta.join(", ")}]`;

const nums = [1.5, -2, 300];
console.log(show(Int8Array.from(nums, (x) => x * 2)));
console.log(show(Uint8Array.from(nums, (x) => x * 2)));
console.log(show(Uint8ClampedArray.from(nums, (x) => x * 2)));
console.log(show(Int16Array.from(nums, (x) => x * 2)));
console.log(show(Uint16Array.from(nums, (x) => x * 2)));
console.log(show(Int32Array.from(nums, (x) => x * 2)));
console.log(show(Uint32Array.from(nums, (x) => x * 2)));
console.log(show(Float16Array.from(nums, (x) => x * 2)));
console.log(show(Float32Array.from(nums, (x) => x * 2)));
console.log(show(Float64Array.from(nums, (x) => x * 2)));

// Array-like and iterable sources.
const arrayLike = { length: 3, 0: 4, 1: 5, 2: 6 };
console.log(show(Int16Array.from(arrayLike, (x: number) => x + 1)));
console.log(show(Float32Array.from(new Set([7, 8, 9]), (x) => x / 2)));
console.log(show(Uint32Array.from(gen([10, 11]), (x) => x * 3)));
console.log(show(Float64Array.from("123", (s) => Number(s) * 10)));

// mapFn receives (value, index) and nothing else.
const seen: string[] = [];
Int32Array.from([9, 8, 7], function (this: unknown, ...args: unknown[]) {
  seen.push(JSON.stringify(args));
  return 0;
});
console.log(seen.join(" "));

// thisArg is the mapFn receiver.
const scale = { k: 100 };
console.log(
  show(
    Float64Array.from(
      [1, 2, 3],
      function (this: { k: number }, x: number, i: number) {
        return x * this.k + i;
      },
      scale,
    ),
  ),
);
console.log(
  show(
    Uint8ClampedArray.from(
      arrayLike,
      function (this: { k: number }, x: number) {
        return x * this.k;
      },
      scale,
    ),
  ),
);

// Without a mapFn, and with an explicit undefined one.
console.log(show(Float64Array.from([1, 2])));
console.log(show(Int8Array.from(gen([3, 4]))));
console.log(show(Uint16Array.from([5, 6], undefined)));

// BigInt kinds.
console.log(show(BigInt64Array.from([1n, -2n], (x) => x * 3n)));
console.log(show(BigUint64Array.from([1n, 2n], (x, i) => x + BigInt(i))));
console.log(show(BigInt64Array.from(new Set([5n]), (x) => -x)));
console.log(show(BigUint64Array.from({ length: 2, 0: 7n, 1: 8n }, (x: bigint) => x * x)));
console.log(
  show(
    BigInt64Array.from(
      [1n, 2n],
      function (this: { b: bigint }, x: bigint) {
        return x + this.b;
      },
      { b: 40n },
    ),
  ),
);

// A non-callable mapFn is a TypeError.
try {
  Float32Array.from([1], 5 as any);
} catch (error) {
  console.log((error as Error).name);
}

// The source is exhausted before the first callback.
const mutated = [1, 2];
console.log(
  show(
    Float64Array.from(mutated, (x, i) => {
      if (i === 0) mutated[1] = 9;
      return x;
    }),
  ),
);

// Each result is converted before the next callback runs.
try {
  BigInt64Array.from([1, 2] as any, (x: any) => {
    console.log("map", x);
    return x;
  });
} catch (error) {
  console.log((error as Error).name);
}

// Arguments after thisArg are evaluated; a computed name calls the same function.
console.log(show((Int16Array as any).from([1], (x: number) => x, undefined, console.log("extra"))));
console.log(show(Float32Array["from"]([1, 2], (x) => x * 2)));
const spread: any = [[1, 2], (x: number) => x * 5];
console.log(show((Int8Array as any).from(...spread)));

// The pending values, the callback and the result survive collections.
const junk: unknown[] = [];
function churn(i: number) {
  for (let j = 0; j < 2000; j++) junk[j % 64] = { i, j, s: "x" + i + j };
}
const objects: { v: number; s: string }[] = [];
for (let i = 0; i < 200; i++) objects.push({ v: i, s: "str" + i });
const sum = (ta: any) => {
  let total: any = ta[0];
  for (let i = 1; i < ta.length; i++) total += ta[i];
  return total;
};
console.log(
  sum(
    Float64Array.from(objects as any, (x: any, i) => {
      churn(i);
      return x.v + x.s.length;
    }),
  ),
);
const bigs = new Set(objects.map((x) => BigInt(x.v) * 10000000000n));
console.log(
  sum(
    BigInt64Array.from(bigs, (x, i) => {
      churn(i);
      return x + 1n;
    }),
  ),
);
class Sub extends Float64Array {}
const sub = Sub.from(objects as any, (x: any, i: number) => {
  churn(i);
  return x.s.length;
});
console.log(sub instanceof Sub, sum(sub));
