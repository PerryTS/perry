// A name that the namespace does not export is undefined, also when another
// module of the file exports it.
import * as ns from "./fixtures/namespace_own_members.ts";
import { elsewhere, value } from "./fixtures/namespace_other_members.ts";
console.log(elsewhere(), value, ns.here(), (ns as any).elsewhere, (ns as any).value);
for (const call of [() => (ns as any).elsewhere(), () => (ns as any).elsewhere(...[1])]) {
  try { console.log(call()); } catch (e: any) { console.log(e.name, e.message); }
}
