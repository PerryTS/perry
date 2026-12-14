// A builtin function's own keys are `length` then `name`, as in Node, for
// every way the runtime births one: global functions, statics, prototype
// methods, accessors, namespace members and native module exports.
const show = (n: string, f: any) => console.log(n, Reflect.ownKeys(f).map(String).join(","));
show("Math.max", Math.max);
show("Math.random", Math.random);
show("Array.prototype.push", Array.prototype.push);
show("parseInt", parseInt);
show("Object.keys", Object.keys);
show("JSON.parse", JSON.parse);
show("Promise.resolve", Promise.resolve);
show("String.prototype.slice", String.prototype.slice);
show("Date.now", Date.now);
show("console.log", console.log);
show("Map size getter", Object.getOwnPropertyDescriptor(Map.prototype, "size")!.get);
show("Number.isInteger", Number.isInteger);
show("Reflect.get", Reflect.get);
const fs = require("fs");
show("fs.readFileSync", fs.readFileSync);
const path = require("path");
show("path.join", path.join);
const util = require("util");
show("util.format", util.format);
show("Buffer.from", Buffer.from);
show("process.cwd", process.cwd);
show("bound", (function f(a: any, b: any) {}).bind(null));
console.log(Object.keys(Object.getOwnPropertyDescriptors(Math.min)).join(","));
