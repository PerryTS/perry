// LAZY2 step 1: an unborn builtin constructor answers every own-key question
// as its born family does. Each case is the first touch of its family.

const log = (...xs: unknown[]) => console.log(...xs);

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
