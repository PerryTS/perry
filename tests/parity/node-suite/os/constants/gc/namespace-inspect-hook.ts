// parity-gc: stress
// #17145: printing a namespace runs the inspect hooks and getters of its
// values, which can collect. The keys after them still print.
import * as os from "node:os";
import * as util from "node:util";

function churn(): number {
  const kept: any[] = [];
  for (let i = 0; i < 40; i++) kept.push({ i, s: "k" + i });
  return kept.length;
}
const table: any = os.constants.priority;
table.hooked = { [util.inspect.custom]: () => "hooked " + churn() };
table.after = { text: "after the hook" };
table.last = "last";
table[Symbol("tag")] = { deep: "symbol" };
Object.defineProperty(table, "after", {
  get() { churn(); return this === table; },
  enumerable: true,
  configurable: true,
});
for (let round = 0; round < 3; round++) {
  console.log(util.inspect(table));
  console.log(util.inspect(table, { getters: true }));
}
