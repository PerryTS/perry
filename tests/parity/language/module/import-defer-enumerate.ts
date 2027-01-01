// Whatever lists the properties of a deferred namespace evaluates its module
// and finds the exports.
import defer * as ns from "./fixtures/import_defer_enumerate.ts";

const get = (): any => ns;
console.log("start");
console.log({ ...ns });
console.log({ z: 0, ...get(), y: 1 });
console.log(JSON.stringify(ns), JSON.stringify({ x: get() }), JSON.stringify(ns, null, 1));
console.log(Object.keys(ns), Object.values(ns), Object.entries(ns));
console.log(Object.assign({}, ns));
const { a, ...rest } = get();
console.log(a, rest);
for (const k in ns) console.log(k);
