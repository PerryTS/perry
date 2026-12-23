// R-NUM-GLOBAL: exported live bindings, read in the declaring module and here.
import { counter, total, bump, read } from "./fixtures/module_numbers_lib.ts";
import * as ns from "./fixtures/module_numbers_lib.ts";
let local = 0;
function probeHere() { return counter + 1; }
for (let i = 0; i < 20; i++) { bump(); local = local + counter; }
console.log(probeHere(), counter + total, read() + 1, local + 1, ns.counter + 1);
async function main() {
  const m = await import("./fixtures/module_numbers_dyn.ts");
  console.log(m.value + 1, m.tick() + 1, m.value + 1);
  m.tick();
  console.log(m.value + 0.5);
}
main();
