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
