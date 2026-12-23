// An empty blob that a user function returns stays a blob, not NULL.
import { DatabaseSync } from "node:sqlite";

const db = new DatabaseSync(":memory:");
db.function("same", (value: any) => value);
db.function("empty", () => new Uint8Array(0));
db.aggregate("last", { start: null, step: (_: any, value: any) => value } as any);
for (const expression of ["same(x'')", "same(x'01')", "empty()", "last(x'')", "same(NULL)"]) {
  console.log(expression, JSON.stringify(db.prepare(`SELECT typeof(${expression}) AS t, length(${expression}) AS n`).get()));
}
db.close();
