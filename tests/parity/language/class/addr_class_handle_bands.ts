// End-to-end exercise of the handle-vs-heap-pointer classification bands
// (`perry-runtime/src/value/addr_class.rs`), in the #4800 shape: a Web Fetch `Headers` handle
// (POINTER_TAG payload in the fetch band, NOT a heap address) flowing through for-of / spread / ...
// Fetch-band handle (id in [0x40000, 0xE0000), pointer-tagged, no GcHeader).
const h = new Headers();
h.set("content-type", "application/json");
h.set("x-perry", "1");

// #4800: lazy for-of routes the handle through js_get_iterator →
// is_builtin_iterator_class_id; a low floor deref'd the id as a GcHeader.
const pairs: string[] = [];
for (const [k, v] of h) {
    pairs.push(k + "=" + v);
}
pairs.sort();
console.log(pairs.join(","));

// Spread over the handle (flat_clone handle @@iterator path).
const spread = [...h];
console.log("spread:" + spread.length);

// Classification probes that all magnitude-check before dereferencing.
console.log("typeof:" + typeof h);
console.log("isArray:" + Array.isArray(h));
console.log("instanceofMap:" + (h instanceof Map));

// Real heap collections — is_registered_map/is_registered_set brand checks
// (registry-first after #4665) must still say yes for these...
const m = new Map<string, number>();
m.set("a", 1);
const s = new Set<number>([1, 2, 3]);
console.log("map:" + (m instanceof Map) + ":" + m.get("a") + ":" + m.size);
console.log("set:" + (s instanceof Set) + ":" + s.has(2) + ":" + s.size);

// ...and plain heap objects/arrays/Dates keep their identities.
const obj = { x: 1, y: "z" };
const arr = [1, 2, 3];
const d = new Date(0);
console.log(JSON.stringify(obj));
console.log(arr.map((n: number) => n * 2).join("-"));
console.log("date:" + (d instanceof Date) + ":" + d.getTime());
