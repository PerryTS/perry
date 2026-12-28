// Two modules import each other: the one that runs first calls the functions of
// the other, and its own ones through it, before the consts they read are declared.
import { askSecond, countKeys } from "./fixtures/builtin_function_alias_cycle/first.ts";
import { isList } from "./fixtures/builtin_function_alias_cycle/second.ts";

console.log("entry", countKeys({ a: 1, b: 2 }), askSecond([1]), isList("a"));
