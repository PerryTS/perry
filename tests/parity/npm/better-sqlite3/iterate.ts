// Statement.iterate: the iterator, what an early end releases, and the calls
// that a running iteration refuses.
import Database from "better-sqlite3";

const db = new Database(":memory:");
db.exec("CREATE TABLE t (v); INSERT INTO t VALUES (1), (2), (3), (4)");
const attempt = (label: string, call: () => unknown) => {
  try {
    console.log(label, JSON.stringify(call()));
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};

const all = db.prepare("SELECT v FROM t ORDER BY v");
const insert = db.prepare("INSERT INTO t VALUES (?)");
const other = db.prepare("SELECT count(*) AS n FROM t");
for (const row of all.iterate()) console.log(JSON.stringify(row));
console.log("spread", JSON.stringify([...all.iterate()]));
const above = db.prepare("SELECT v FROM t WHERE v > ? AND v < @top");
console.log("bound", JSON.stringify(Array.from(above.iterate(1, { top: 4 }))));
console.log("no rows", JSON.stringify([...above.iterate(9, { top: 4 })]));

const iterator: any = all.iterate();
console.log(Object.keys(iterator).join(), iterator.statement === all);
console.log(iterator[Symbol.iterator]() === iterator, typeof iterator.next, typeof iterator.return);
attempt("next", () => iterator.next());
console.log("busy", (all as any).busy, (other as any).busy);
attempt("same statement get", () => all.get());
attempt("same statement iterate", () => all.iterate());
attempt("same statement pluck", () => all.pluck());
attempt("same statement columns", () => all.columns());
attempt("other reader", () => other.get());
attempt("run", () => insert.run(9));
attempt("exec", () => db.exec("DELETE FROM t"));
attempt("pragma", () => db.pragma("user_version"));
attempt("prepare", () => typeof db.prepare("SELECT 2"));
attempt("close", () => db.close());
attempt("transaction", () => db.transaction(() => 1)());
attempt("return", () => iterator.return());
attempt("next after return", () => iterator.next());
attempt("return again", () => iterator.return());
console.log("busy", (all as any).busy);
attempt("run after return", () => insert.run(5).changes);

for (const row of all.iterate() as any) {
  if (row.v === 2) break;
}
attempt("run after break", () => insert.run(6).changes);
try {
  for (const row of all.iterate() as any) throw new Error(`body ${row.v}`);
} catch (error: any) {
  console.log(error.message);
}
attempt("run after throw", () => insert.run(7).changes);

const first: any = all.iterate();
const second: any = db.prepare("SELECT v FROM t ORDER BY v DESC").iterate();
attempt("two at once", () => [first.next(), second.next(), first.next(), second.next()]);
first.return();
attempt("one still open", () => insert.run(8));
second.return();
attempt("none open", () => insert.run(8).changes);

const finished: any = db.prepare("SELECT 1 AS one").iterate();
attempt("steps", () => [finished.next(), finished.next(), finished.next()]);
attempt("run after the end", () => insert.run(10).changes);

const failing: any = db
  .prepare("SELECT abs(CASE v WHEN 3 THEN -9223372036854775807 - 1 ELSE v END) AS x FROM t")
  .iterate();
attempt("row 1", () => failing.next());
attempt("row 2", () => failing.next());
attempt("row 3 fails", () => failing.next());
attempt("after the failure", () => failing.next());
attempt("run after the failure", () => insert.run(11).changes);
attempt("iterate a writer", () => insert.iterate(1));
attempt("too few", () => above.iterate(1));
attempt("run after a refusal", () => insert.run(12).changes);
db.close();
attempt("closed", () => all.iterate());
