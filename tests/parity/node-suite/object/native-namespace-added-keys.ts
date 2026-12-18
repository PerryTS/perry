// #17145: a property added to a native namespace is an own enumerable key, listed after the exports.
import path from "node:path";

const p: any = path;
const exportCount = Object.keys(p).length;
p.extra = 1;
const k = "dyn";
p[k] = 2;
p.join = p.join;
const keys = Object.keys(p);
console.log(keys.length - exportCount, keys.slice(exportCount));
const seen: string[] = [];
for (const x in p) if (x === "extra" || x === "dyn") seen.push(x);
console.log(seen);
console.log(Object.entries(p).filter(([x]) => x === "extra" || x === "dyn"));
console.log(Object.getOwnPropertyNames(p).filter((x) => x === "extra" || x === "dyn"));
delete p.extra;
console.log(Object.keys(p).includes("extra"), Object.keys(p).includes("dyn"));
