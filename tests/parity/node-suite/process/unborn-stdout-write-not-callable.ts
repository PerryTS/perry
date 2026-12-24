// R-STDOUT-WRITE-UNBORN: a `process.stdout.write` that is not callable throws
// node's TypeError, named after the call expression, for every kind of value.
const results: string[] = [];
const values: unknown[] = [5, "s", {}, null, undefined, true, Symbol("w")];
for (const v of values) {
  (process.stdout as any).write = v;
  try {
    process.stdout.write("x");
    results.push("no throw");
  } catch (e) {
    results.push((e as Error).constructor.name + ": " + (e as Error).message);
  }
  delete (process.stdout as any).write;
}
console.log(results.join("\n"));
process.stdout.write("restored\n");
