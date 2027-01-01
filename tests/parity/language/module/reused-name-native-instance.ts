// An export is the variable of the module, also where a block of that module
// gives the same name to a built-in object.
import { form, s, t, u } from "./fixtures/reused-name-native-instance.ts";

console.log(s.get("a"), s.size, t.get("a"), t.size, u.get("a"), form.get("a"));
{ const s = new Headers({ a: "headers" }); console.log(s.get("a")); }
console.log(s.get("a"), s.size);
