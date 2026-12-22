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
// Re-created keys go last, array indices first, and definitions keep attributes.
p.extra = 3;
p[2] = "two";
p[1] = "one";
const added = () => Object.keys(p).filter((x) => /^(\d+|extra|dyn)$/.test(x)).join();
console.log(added(), Object.keys(p).slice(0, 2).join());
console.log(Object.getOwnPropertyDescriptor(p, "extra"), Object.getOwnPropertyDescriptor(p, "none"));
console.log(Object.hasOwn(p, "extra"), p.propertyIsEnumerable("extra"), Object.hasOwn(p, "none"));
console.log({ ...p }.extra, Object.assign({}, p).dyn);
Object.defineProperty(p, "extra", { value: 3, enumerable: false });
console.log(added(), "extra" in { ...p }, p.propertyIsEnumerable("extra"));
console.log(Object.getOwnPropertyNames(p).includes("extra"), Object.getOwnPropertyDescriptor(p, "extra"));
// Object.assign visits indices ascending first, and looks at each key again
// when it reaches it: a target setter can hide or delete a later one.
import url from "node:url";
const u: any = url;
u["10"] = 10;
u["9"] = 9;
u.first = 1;
u.hidden = 2;
u.gone = 3;
const visited: string[] = [];
const target: any = new Proxy({} as any, {
  set(t, key, value) {
    if (/^(\d+|parse|first|hidden|gone)$/.test(String(key))) visited.push(String(key));
    if (key === "first") {
      Object.defineProperty(u, "hidden", { enumerable: false });
      delete u.gone;
    }
    t[key] = value;
    return true;
  },
});
Object.assign(target, u);
console.log(visited.join(), "hidden" in target, "gone" in target);
