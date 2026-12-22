// A method patched on the strict callable survives later reads of `strict`.
import * as assertNs from "node:assert";
import * as strictNs from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const strict = strictNs.strict;
const original = strict.equal;
const patched = () => "patched";
(strict as any).equal = patched;

console.log("namespace re-read:", Reflect.get(strictNs, "strict").equal === patched);
console.log("parent re-read:", Reflect.get(assertNs, "strict").equal === patched);
console.log("require re-read:", require("node:assert/strict").equal === patched);
console.log("require parent:", require("node:assert").strict.equal === patched);
console.log("patched call:", (Reflect.get(strictNs, "strict") as any).equal(1, 2));
(strict as any).equal = original;
console.log("restored:", strictNs.strict.equal === original);
