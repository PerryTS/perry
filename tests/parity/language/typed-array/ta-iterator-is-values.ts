// %TypedArray%.prototype[@@iterator] is the same function object as
// %TypedArray%.prototype.values.
const TAP: any = Object.getPrototypeOf(Uint8Array.prototype);
const ta = new Uint8Array([4, 5]);
console.log(ta[Symbol.iterator] === ta.values, TAP[Symbol.iterator] === TAP.values);
console.log((Uint8Array.prototype as any)[Symbol.iterator] === Uint8Array.prototype.values);
console.log(new Float64Array(1)[Symbol.iterator] === new BigInt64Array(1).values);
console.log(TAP[Symbol.iterator].name, TAP.values.name, typeof ta[Symbol.iterator]);
console.log([...ta[Symbol.iterator]()].join(","), [...ta.values()].join(","));
// The iterator reads the view at each step: a write ahead of the cursor is seen.
const w: any = new Uint8Array([1, 2, 3]);
const seen: number[] = [];
for (const v of w) { seen.push(v); if (v === 1) w[2] = 9; }
const it = w[Symbol.iterator]();
it.next();
w[1] = 7;
console.log(seen.join(","), it.next().value);
const g = new Float64Array([1, 2, 3]);
const gi = g.values();
gi.next();
g[1] = 5;
console.log(gi.next().value, [...g.keys()].join(","), [...g.entries()].join(";"));
