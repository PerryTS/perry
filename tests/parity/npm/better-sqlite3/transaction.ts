// Database.transaction: the function it returns, its variants, nesting through
// savepoints, and what stays in the table when the function throws.
import Database from "better-sqlite3";

const statements: string[] = [];
const db = new Database(":memory:", { verbose: (sql: any) => statements.push(sql) });
db.exec("CREATE TABLE t (v UNIQUE)");
const insert = db.prepare("INSERT INTO t VALUES (?)");
const values = () => db.prepare("SELECT v FROM t ORDER BY v").all().map((row: any) => row.v);
const log = (label: string) => {
  console.log(label, JSON.stringify(statements.splice(0)), "in", db.inTransaction);
  const stored = JSON.stringify(values());
  statements.length = 0;
  console.log("  rows", stored);
};
const attempt = (label: string, call: () => unknown) => {
  try {
    console.log(label, call());
  } catch (error: any) {
    console.log(label, error?.name, error?.code, error?.message);
  }
  log(label);
};

const addAll = db.transaction((list: number[], note?: string) => {
  for (const value of list) insert.run(value);
  return `${list.length} ${note} ${db.inTransaction}`;
});
log("created");
attempt("commit", () => addAll([1, 2], "note"));
attempt("constraint", () => addAll([3, 1]));
attempt("deferred", () => addAll.deferred([4]));
attempt("immediate", () => addAll.immediate([5]));
attempt("exclusive", () => addAll.exclusive([6]));
attempt("throws", () =>
  db.transaction(() => {
    insert.run(7);
    throw new RangeError("from the function");
  })(),
);
attempt("throws a value", () => {
  try {
    db.transaction(() => {
      throw "text";
    })();
  } catch (error) {
    return error;
  }
});

const inner = db.transaction((value: number, fail: boolean) => {
  insert.run(value);
  if (fail) throw new Error("inner");
  return value;
});
attempt("nested", () =>
  db.transaction(() => {
    insert.run(10);
    inner(11, false);
    try {
      inner.exclusive(12, true);
    } catch (error: any) {
      console.log("caught", error.message, db.inTransaction);
    }
    insert.run(13);
    return "outer";
  })(),
);
attempt("nested, outer throws", () =>
  db.transaction(() => {
    inner(20, false);
    inner(21, true);
  })(),
);
attempt("the function rolls back", () =>
  db.transaction(() => {
    insert.run(30);
    db.exec("ROLLBACK");
    throw new Error("after a rollback");
  })(),
);
attempt("manual BEGIN", () => {
  db.exec("BEGIN");
  inner(40, false);
  db.exec("ROLLBACK");
});
attempt("async", () => db.transaction(async () => insert.run(50))());

const shape = db.transaction(function (this: any, a: number, b: number) {
  return [this, a, b];
});
console.log(shape.name, shape.length, Object.keys(shape).join());
console.log((shape as any).default === shape, (shape as any).database === db);
console.log(shape.deferred.name, (shape.deferred as any).immediate === shape.immediate);
console.log(JSON.stringify(shape.call({ self: 1 }, 2, 3)));
statements.length = 0;
for (const value of [undefined, null, 1, "f", {}] as any[])
  attempt(`argument ${typeof value}`, () => db.transaction(value));
db.close();
try {
  addAll([1]);
} catch (error: any) {
  console.log(error.name, error.message);
}
try {
  db.transaction(() => 1);
  console.log("created on a closed database");
} catch (error: any) {
  console.log(error.name, error.message);
}
