// The callee and the receiver that an import of a CommonJS module names are read before an argument that suspends.
import { box, call, change, Made } from "./fixtures/live-commonjs.cjs";
import { box as boxed } from "./fixtures/live-commonjs-reexport.ts";

const later = async () => (await null, change());

// All of them start, and read what they call, before the first change.
const results = await Promise.all([
  (async () => box.m(await later()))(),
  (async () => boxed.m(await later()))(),
  (async () => call(await later()))(),
  (async () => new Made(await later()))(),
  (async () => Made.make(await later()))(),
]);
console.log(JSON.stringify(results));
