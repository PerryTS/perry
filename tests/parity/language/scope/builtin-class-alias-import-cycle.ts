// Two modules import each other: the one that runs first calls the functions of
// the other, and its own ones through it, before the consts they read are declared.
import { askSecond, hostOf } from "./fixtures/builtin_class_alias_cycle/first.ts";
import { byteLength } from "./fixtures/builtin_class_alias_cycle/second.ts";

console.log("entry", hostOf("http://c.d/"), askSecond("abcd"), byteLength("é"));
