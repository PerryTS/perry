// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=17625 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_VERIFY_EVACUATION=1
// #17625: a cell's inspect hook, a row's getter or a column's `toString` can
// collect and move the table's data. The cells after it still print.
import * as util from "node:util";

function churn(): number {
  const kept: any[] = [];
  for (let i = 0; i < 40; i++) kept.push({ i, s: "k" + i });
  return kept.length;
}
const hook = () => ({ [util.inspect.custom]: () => "hooked " + churn() }) as any;
const column = (name: string) => ({ toString() { churn(); return name; } }) as any;

for (let round = 0; round < 2; round++) {
  // Columns: each names a property, by its string.
  console.table([{ a: 1, b: "b" + 1 }, { a: 2 }], [column("a"), "b", column("c")]);
  // Rows that are objects, arrays, and neither.
  console.table([{ a: hook(), b: { x: 1 } }, { a: "s" + 1, b: hook() }, { b: "t" + 2 }]);
  console.table([{ get a() { return churn(); }, b: { x: 1 } }, { a: "s" + 1 }]);
  console.table([[hook(), { x: 1 }], ["s" + 1, , hook()], hook(), "last" + 1]);
  console.table([1, hook(), "s" + 1]);
  // One object: plain values, a getter, and nested rows.
  console.table({ a: hook(), b: "s" + 1 });
  console.table({ get a() { return churn(); }, b: "s" + 1 });
  console.table({ first: { a: hook(), b: "s" + 1 }, second: { a: { y: 2 } } });
  // Collections.
  console.table(new Map<any, any>([[hook(), "v" + 1], ["k" + 1, hook()], [{ k: 2 }, "v" + 2]]));
  console.table(new Set<any>([hook(), { v: 1 }, "s" + 1]));
}

// A name whose `toString` adds another one: the table ends.
let names = 0;
const properties: any[] = [];
const naming = { toString: () => { if (names++ < 3) properties.push("b"); return "a"; } };
properties.push(naming, "b");
console.table([{ a: 1, b: 2 }], properties);
