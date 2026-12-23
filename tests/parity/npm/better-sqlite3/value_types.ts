// The type of a value survives both directions: a blob is read as a Buffer, a
// number is bound as REAL and a BigInt as INTEGER.
import Database from "better-sqlite3";

const db = new Database(":memory:");
const show = (label: string, value: any) =>
  console.log(
    label,
    JSON.stringify(value, (_, v) => (typeof v === "bigint" ? `${v}n` : v)),
  );

db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY, b BLOB, r, i INTEGER, s TEXT)");
const insert = db.prepare("INSERT INTO t VALUES (?, ?, ?, ?, ?)");
insert.run(1, Buffer.from([1, 2, 255]), 5, 5, 5);
insert.run(2, Buffer.alloc(0), 5n, 5n, 5n);
insert.run(3, null, 1.5, 1.5, 1.5);
insert.run(4n, new Uint8Array([7, 8]), -0, 2 ** 53, 1e300);
insert.run(5, "text", 9223372036854775807n, -9223372036854775808n, null);

const types = "SELECT typeof(id) id, typeof(b) b, typeof(r) r, typeof(i) i, typeof(s) s FROM t";
for (const row of db.prepare(types).all()) show("types", row);
for (const row of db.prepare("SELECT quote(r) r, quote(i) i, quote(s) s FROM t").all())
  show("stored", row);

const check = (label: string, value: any) =>
  console.log(label, Buffer.isBuffer(value), value instanceof Uint8Array, value?.length, value);
const one: any = db.prepare("SELECT b FROM t WHERE id = ?");
check("get", one.get(1).b);
check("empty", one.get(2).b);
check("null", one.get(3).b);
check("Uint8Array", one.get(4).b);
for (const row of db.prepare("SELECT b FROM t ORDER BY id").all() as any[]) check("all", row.b);
const raw: any = db.prepare("SELECT b, id FROM t ORDER BY id");
raw.raw();
check("raw get", raw.get()[0]);
for (const row of raw.all()) check("raw all", row[0]);

// The Buffer is a copy, and binds again as the same blob.
const copy = one.get(1).b;
copy[0] = 9;
check("changed copy", copy);
check("stored row", one.get(1).b);
show("bound again", db.prepare("SELECT id FROM t WHERE b = ?").get(one.get(1).b));
check("any receiver", (one as any)["get"](1).b);

const half = "SELECT v / 2 AS half, typeof(v) AS type FROM (SELECT ? AS v)";
for (const value of [5, 5n, 5.5, -7, 2 ** 53, NaN, Infinity]) show("half", db.prepare(half).get(value));
show("limit", db.prepare("SELECT id FROM t ORDER BY id LIMIT ?").all(2));
show("integer key", db.prepare("SELECT id FROM t WHERE id = ?").get(3));

const wide = db.prepare("SELECT r, i FROM t WHERE id = 5");
show("number", wide.get());
wide.safeIntegers();
show("bigint", wide.get());
insert.safeIntegers();
show("run", insert.run(9007199254740993n, null, null, null, null));
insert.safeIntegers(false);
show("run", insert.run(9007199254740995n, null, null, null, null));

// Text that is not UTF-8 is read as text, not as NULL.
show("invalid UTF-8", db.prepare("SELECT CAST(x'61ff62' AS TEXT) AS v").get());

// Only the rows of the statement itself count, not those of a trigger.
db.exec("CREATE TABLE a (x); CREATE TABLE log (x)");
db.exec("CREATE TRIGGER tr AFTER INSERT ON a BEGIN INSERT INTO log VALUES (new.x), (0); END");
show("trigger", db.prepare("INSERT INTO a VALUES (?)").run(1).changes);
show("no write", db.prepare("DELETE FROM a WHERE x = 99").run().changes);

// A refused second statement has no effect.
db.pragma("foreign_keys = ON");
const attempt = (label: string, run: () => any) => {
  try {
    run();
    console.log(label, "ok");
  } catch (error: any) {
    console.log(label, error.name, error.message);
  }
};
attempt("pragma", () => db.pragma("user_version; PRAGMA foreign_keys = OFF"));
attempt("prepare", () => db.prepare("SELECT ';'; PRAGMA foreign_keys = OFF"));
for (const first of [
  "SELECT ';--'",
  'SELECT 1 AS ";--"',
  "SELECT 1 AS `;/*`",
  "SELECT 1 AS [;--]",
  "SELECT 1 /* ; -- */",
])
  attempt(first, () => db.prepare(`${first}; PRAGMA foreign_keys = OFF`));
attempt("pragma comment", () => db.pragma("user_version /* ; -- */; PRAGMA foreign_keys = OFF"));
attempt("comment", () => db.pragma("user_version; /* ; */ -- PRAGMA foreign_keys = OFF"));
attempt("garbage", () => db.prepare("SELECT 1; garbage"));
show("foreign_keys", db.pragma("foreign_keys", { simple: true }));
db.close();
