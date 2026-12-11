// Lazy realm step 1 under collection pressure: a static read is the first
// observation of its family, deep inside an allocating loop after several
// minor collections.
let keep: any = null;
let fromLen = -1;
let fromProto = false;
let mapSize = -1;
let mapProto = false;
for (let i = 0; i < 400000; i++) {
  keep = { v: i, next: i % 64 === 0 ? null : keep, s: "s" + i };
  if (i === 150000) {
    // Array: first observation is the static `Array.from`.
    const arr = Array.from({ length: 3 } as any, (_: any, k: number) => k * 2);
    fromLen = arr.length;
    fromProto = Object.getPrototypeOf(arr) === Array.prototype;
  }
  if (i === 250000) {
    // Map: first observation is `Map.groupBy`, then a young instance.
    const groups = Map.groupBy([1, 2, 3, 4] as any, (n: number) => n % 2);
    mapSize = groups.size;
    mapProto = Object.getPrototypeOf(groups) === Map.prototype && groups instanceof Map;
  }
}
console.log("from", fromLen, fromProto, Array.from("abc").join(","));
console.log("map", mapSize, mapProto, new Map([[1, 2]]).get(1));
console.log("last", keep.v, keep.s);
