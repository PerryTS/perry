import fs from "node:fs";
import * as fsNs from "node:fs";

// fs.constants is an ordinary null-prototype object whose own keys are its
// constants, in Node's order, each a read-only enumerable data property.
const c = fs.constants;
const keys = Object.keys(c);
console.log("keys:", keys.join(","));
console.log("names agree:", Object.getOwnPropertyNames(c).join(",") === keys.join(","));
console.log("namespace import agrees:", Object.keys(fsNs.constants).join(",") === keys.join(","));
console.log("promises agrees:", Object.keys(fs.promises.constants).join(",") === keys.join(","));
console.log("hasOwn:", Object.hasOwn(c, "O_RDONLY"), Object.prototype.hasOwnProperty.call(c, "S_IFMT"));
console.log("in:", "O_RDONLY" in c, "COPYFILE_EXCL" in c, "toString" in c);
console.log("descriptor:", JSON.stringify(Object.getOwnPropertyDescriptor(c, "O_RDONLY")));
console.log("prototype is null:", Object.getPrototypeOf(c) === null);
console.log("JSON:", JSON.stringify(c));
console.log("JSON pretty agrees:", JSON.stringify(c, null, 1) === JSON.stringify(JSON.parse(JSON.stringify(c)), null, 1));
const fi: string[] = [];
for (const k in c) fi.push(k);
console.log("for-in agrees:", fi.join(",") === keys.join(","));
const copy = { ...c };
console.log("spread agrees:", Object.keys(copy).join(",") === keys.join(","), copy.O_WRONLY === c.O_WRONLY);
console.log("entries agree:", Object.entries(c).every(([k, v]) => c[k as keyof typeof c] === v && typeof v === "number"));
console.log("no internal key:", !keys.includes("__module__") && !Object.hasOwn(c, "__module__"));
try {
  (c as any).O_RDONLY = 99;
  console.log("write: no throw", c.O_RDONLY);
} catch (e) {
  console.log("write:", (e as Error).constructor.name, c.O_RDONLY);
}
// [[Set]] through Reflect and [[DefineOwnProperty]] answer from the same descriptor.
console.log("Reflect.set:", Reflect.set(c, "O_WRONLY", 99), Reflect.set(c, "O_WRONLY", 99, {}), c.O_WRONLY);
console.log("define other value:", Reflect.defineProperty(c, "O_RDWR", { value: 99 }), c.O_RDWR);
console.log("define accessor:", Reflect.defineProperty(c, "O_RDWR", { get: () => 99 }), c.O_RDWR);
console.log("define same value:", Reflect.defineProperty(c, "O_RDWR", { value: 2 }));
console.log("descriptor kept:", JSON.stringify(Object.getOwnPropertyDescriptor(c, "O_RDWR")));
const computed = ["O", "WRONLY"].join("_");
try {
  (c as any)[computed] = 99;
  console.log("computed write: no throw", c.O_WRONLY);
} catch (e) {
  console.log("computed write:", (e as Error).constructor.name, c.O_WRONLY);
}
