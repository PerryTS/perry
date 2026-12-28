// A spread or Object.assign of a typed array copies its elements, then its named properties in
// creation order, then its symbols (CopyDataProperties over the typed array's [[OwnPropertyKeys]]).
const show = (label: string, o: any): void =>
  console.log(label, Reflect.ownKeys(o).map((k) => String(k) + "=" + String(o[k]) + ":" + typeof o[k]).join(" "));

const kinds: any[] = [
  Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array,
  (globalThis as any).Float16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array,
];
for (const Kind of kinds) {
  const big = Kind === BigInt64Array || Kind === BigUint64Array;
  const source = new Kind(big ? [1n, 200n, 3n] : [1, 200, 3]);
  show(Kind.name, { ...source });
  show("  after a key", { a: 1, ...source });
  show("  assign", Object.assign({}, source));
  show("  subarray", { ...source.subarray(1) });
  show("  empty", { ...new Kind(0) });
}
show("Buffer", { ...Buffer.from([7, 8]) });

const numbers = new Float64Array([1.5, -2, NaN]);
show("before a key", { ...numbers, 1: "later", z: 0 });
show("two sources", { ...numbers, ...new Int16Array([9]) });
show("onto keys", Object.assign({ b: 1, 2: "old" }, numbers));
console.log(Object.assign([0, 0, 0, 0], new Int32Array([5, 6])).join());

// Named properties: creation order, enumerable ones only, a getter is called.
const tag = Symbol("tag");
const named: any = new Float32Array([0.5, 2]);
named.z = "z";
named[tag] = "symbol";
named.a = "a";
Object.defineProperty(named, "hidden", { value: 1, enumerable: false });
Object.defineProperty(named, "got", { get() { return this.length; }, enumerable: true });
show("named", { ...named });
show("named, after a key", { a: 0, ...named });
show("named, assign", Object.assign({}, named));

// A detached typed array has no elements; its named properties stay.
const detached: any = new Float64Array([1, 2]);
detached.kept = true;
detached.buffer.transfer();
show("detached", { ...detached });

// The keys are listed once, but a key that is gone when its turn comes is skipped.
const shrinking = new Int32Array([1, 2, 3]);
const target: any = {
  set 0(v: number) {
    console.log("set 0", v);
    shrinking.buffer.transfer();
  },
};
Object.assign(target, shrinking);
console.log(Object.keys(target).join());
