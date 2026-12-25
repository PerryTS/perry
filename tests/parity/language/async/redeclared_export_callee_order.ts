// A `var` that its module declares twice is an export assigned again: a call on an import cycle reads it before its argument suspends.
import "./fixtures/redeclared-exports-user.ts";
import { box, result } from "./fixtures/redeclared-exports.mjs";

console.log(JSON.stringify(await result), box.v);
