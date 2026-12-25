// The dates of a Stats when `fs` is re-exported, required or imported at run
// time, in a program that never names their class.
import { fs } from "./fixtures/namespace.ts";
import { mtime } from "./fixtures/required.cjs";

console.log("re-exported", typeof fs.statSync(".").mtime?.getTime());
console.log("required", typeof mtime(".")?.getTime());
const dynamic = await import("node:fs");
console.log("dynamic", typeof dynamic.statSync(".").mtime?.getTime());
