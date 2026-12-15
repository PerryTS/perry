// %TypedArray%.prototype.set converts and stores one element at a time: a throw
// keeps the earlier stores, and a conversion that detaches or shrinks the
// receiver's buffer drops the later ones while every element is still converted.
for (const how of ["detach", "shrink"]) {
  for (const arrayLike of [false, true]) {
    const buffer = new ArrayBuffer(64, { maxByteLength: 64 });
    const target = new Float64Array(buffer);
    let calls = 0;
    const element = (n: number) => ({
      valueOf() {
        calls++;
        if (n === 2) {
          if (how === "detach") buffer.transfer();
          else buffer.resize(16);
        }
        return n;
      },
    });
    const list = [element(1), element(2), element(3), element(4)];
    target.set((arrayLike ? { length: 4, ...list } : list) as any);
    console.log(how, arrayLike, calls, target.length, target[0], target[1], target[2]);
  }
}

const big = new BigInt64Array(4);
try {
  big.set("12x" as any);
} catch (error) {
  console.log((error as Error).name, big.join());
}

// BigInt lanes keep their bits through every copying method.
const lanes = new BigInt64Array([-1n, 2n, -(2n ** 63n), 2n ** 63n - 1n]);
console.log(new BigUint64Array(lanes).join());
console.log(lanes.slice().reverse().join());
console.log(lanes.slice().copyWithin(1, 0).join("-"));
console.log(lanes.filter((value) => value < 0n).join());
console.log(lanes.find((value) => value > 2n));
lanes.set(lanes.subarray(0, 3), 1);
console.log(lanes.join());
