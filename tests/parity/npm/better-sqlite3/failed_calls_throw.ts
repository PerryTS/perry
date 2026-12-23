// A call that fails throws better-sqlite3's error, and nothing is written.
import Database from "better-sqlite3";

const db = new Database(":memory:");
db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY, a TEXT UNIQUE NOT NULL, n CHECK (n < 9))");
db.exec("CREATE TABLE child (t_id REFERENCES t (id))");
db.exec("PRAGMA foreign_keys = ON");
const insert = db.prepare("INSERT INTO t VALUES (?, ?, ?)");
const attempt = (label: string, call: () => unknown) => {
  try {
    call();
    console.log(label, "returned");
  } catch (error: any) {
    console.log(label, error instanceof Error, error.name, error.code, error.message);
  }
};
insert.run(1, "one", 1);

attempt("primary key", () => insert.run(1, "two", 1));
attempt("unique", () => insert.run(2, "one", 1));
attempt("not null", () => insert.run(2, null, 1));
attempt("check", () => insert.run(2, "two", 10));
attempt("foreign key", () => db.prepare("INSERT INTO child VALUES (?)").run(7));
attempt("returning", () => db.prepare("INSERT INTO t VALUES (1, 'x', 1) RETURNING id").get());
attempt("too few", () => insert.run(2, "two"));
attempt("none", () => insert.run());
attempt("too many", () => insert.run(2, "two", 1, 1));
attempt("get too few", () => db.prepare("SELECT ?").get());
attempt("all too many", () => db.prepare("SELECT ?").all(1, 2));
attempt("step error", () => db.prepare("SELECT 1 UNION ALL SELECT abs(-9223372036854775808)").all());
attempt("prepare syntax", () => db.prepare("selec"));
attempt("prepare table", () => db.prepare("SELECT * FROM missing"));
attempt("named", () => db.prepare("SELECT :id").get());
attempt("prepare empty", () => db.prepare(""));
attempt("prepare comment", () => db.prepare("-- nothing"));
attempt("prepare two", () => db.prepare("SELECT 1; SELECT 2"));
attempt("exec syntax", () => db.exec("selec"));
attempt("exec constraint", () => db.exec("INSERT INTO t VALUES (1, 'x', 1)"));
const erased: any = db;
attempt("untyped exec", () => erased.exec("selec"));
attempt("untyped prepare", () => erased.prepare("selec"));
attempt("untyped run", () => erased.prepare("INSERT INTO t VALUES (?, ?, ?)").run(1, "x", 1));

console.log(JSON.stringify(db.prepare("SELECT * FROM t").all()));
insert.run(2, "two", 2);
console.log(JSON.stringify(db.prepare("SELECT count(*) AS n FROM t").get()));
db.close();
attempt("closed", () => insert.run(3, "three", 3));
