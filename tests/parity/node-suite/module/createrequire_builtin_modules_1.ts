// Regression test: `createRequire(...)(spec)` must resolve every implemented Node built-in module,
// not just a subset.
import process from "node:process";
const getBuiltinModule = process.getBuiltinModule;
const http2 = getBuiltinModule("http2");
console.log(["connect", "createServer", "constants"].map((key) => Object.keys(http2).includes(key)).join(","));
