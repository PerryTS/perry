// LAZY2 step 1: an unborn builtin constructor answers every own-key question
// as its born family does. Each case is the first touch of its family.

const log = (...xs: unknown[]) => console.log(...xs);


let bornWm: any, bornSet: any, bornMap: any, bornUrl: any;
const keep: { i: number; s: string }[] = [];
for (let i = 0; i < 50; i++) {
  keep.push({ i, s: "v" + i });
  if (i === 10) {
    // A key outside the realm source's static list.
    log("fromAsync", typeof (Array as any).fromAsync);
    // A symbol-keyed static.
    log("species", (Map as any)[Symbol.species] === Map);
    // Listing all own keys.
    const symbolNames = Object.getOwnPropertyNames(Symbol);
    log("symbol names", ["length", "name", "prototype", "for", "keyFor", "iterator", "asyncIterator"].every((k) => symbolNames.includes(k)));
    // Presence of a declared static.
    log("in", "from" in Array, "nope" in Set);
    // Enumerable own keys (none).
    log("keys", Object.keys(Promise).length);
    // A descriptor.
    const d = Object.getOwnPropertyDescriptor(Number, "MAX_SAFE_INTEGER")!;
    log("descriptor", d.value, d.writable, d.enumerable, d.configurable);
    // Assigning a static on an unborn constructor.
    (BigInt as any).extra = 7;
    log("assign", (BigInt as any).extra, Object.getOwnPropertyNames(BigInt).join(","));
    // Deleting a static on an unborn constructor.
    log("delete", delete (Boolean as any).nope, delete (String as any).raw, typeof (String as any).raw,
      Object.getOwnPropertyNames(String).join(","));
    // Defining a static.
    Object.defineProperty(URL, "tag", { value: 1, enumerable: true });
    log("define", (URL as any).tag, Object.keys(URL).includes("tag"), Object.getOwnPropertyDescriptor(URL, "tag")!.enumerable);
    // instanceof against an unborn constructor.
    log("instanceof", {} instanceof WeakMap, [] instanceof Set);
    bornWm = new WeakMap();
    bornSet = new Set([1, 2]);
    bornMap = new Map([[1, 2]]);
    bornUrl = new URL("http://a.test/x");
  }
}
let sum = 0;
for (const k of keep) sum += k.i + k.s.length;
console.log("keep", keep.length, sum, keep[0].s, keep[49].s);
log("after wm", new WeakMap() instanceof WeakMap, Object.getPrototypeOf(bornWm) === WeakMap.prototype, Object.getPrototypeOf(new WeakMap()) === Object.getPrototypeOf(bornWm), bornWm instanceof WeakMap);
log("after set", Object.getPrototypeOf(bornSet) === Set.prototype, new Set([3]) instanceof Set, bornSet.size, Object.getPrototypeOf(new Set()) === Object.getPrototypeOf(bornSet));
log("after map", Object.getPrototypeOf(bornMap) === Map.prototype, bornMap.get(1), (Map as any)[Symbol.species] === Map, typeof (Map as any).groupBy);
log("after url", Object.getPrototypeOf(bornUrl) === URL.prototype, new URL("http://b.test/").host, (URL as any).tag, typeof URL.canParse, URL.canParse("http://c.test/"));
log("after statics", typeof (Array as any).fromAsync, Array.from([1, 2]).length, Number.isInteger(5), Object.keys(Promise).length);
