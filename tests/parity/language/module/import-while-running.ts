// @ts-nocheck
// `import()` of a module that is still running, or whose dependencies are,
// gives its namespace: the object exists from linking.
import { note, printNotes } from "./fixtures/import_running/note.mjs";
import "./fixtures/import_running/self.mjs";
import "./fixtures/import_running/parent.mjs";
import { fromEntryDependency } from "./fixtures/import_running/entry_dep.mjs";

export let count = 1;
export const label = "entry";
export class Thing { static made = "thing"; }
export default count + 10;
export function bump() { count += 1; return count; }

export async function own() {
  const m = await import("./import-while-running.ts");
  bump();
  return [m.count, m.label, m.default, m.Thing.made, m.Thing === Thing, m.bump === bump].join();
}
own().then((v) => note("entry", v));
fromEntryDependency().then((v) => note(v));

import("./fixtures/import_running/lazy.mjs").then((m) => note("lazy from entry", m.x));

setTimeout(printNotes, 50);
