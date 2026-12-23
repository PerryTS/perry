// A function of a module in an import cycle runs before that module starts and
// creates class instances, literals and closures. They must be complete, stay
// usable after the start, and share their class with later instances.
import { plain } from "./fixtures/import_cycle/classes_late.ts";
import { kept, round, look } from "./fixtures/import_cycle/classes_early.ts";
round("after");
let junk: any[] = [];
for (let i = 0; i < 200000; i++) { junk.push({ i, s: "j" + i }); if (junk.length > 1000) junk = []; }
for (const k of kept) { look("kept", k); if (k.next) console.log(k.next(), k.twice); if (k.who) console.log(k.who()); }
console.log(Object.getPrototypeOf(kept[2]).constructor.name, plain(1).constructor === kept[2].constructor);
