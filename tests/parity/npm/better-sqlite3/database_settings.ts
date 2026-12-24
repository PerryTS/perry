// Database.defaultSafeIntegers, unsafeMode, serialize and loadExtension.
import Database from "better-sqlite3";

const db = new Database(":memory:");
const any: any = db;
const show = (value: any): string =>
  typeof value === "bigint" ? `${value}n` : Buffer.isBuffer(value) ? `Buffer ${value.length}` : JSON.stringify(value);
const attempt = (label: string, call: () => unknown) => {
  try {
    console.log(label, show(call()));
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};
const isDatabase = (value: unknown) => value === db;

db.exec("CREATE TABLE t (v INTEGER); INSERT INTO t VALUES (1), (2), (3)");
const first = "SELECT v FROM t ORDER BY v";
const before = db.prepare(first).pluck();
attempt("default", () => before.get());
attempt("returns the database", () => isDatabase(db.defaultSafeIntegers()));
attempt("prepared before", () => before.get());
const after = db.prepare(first).pluck();
attempt("prepared after", () => after.get());
attempt("turned off for one statement", () => after.safeIntegers(false).get());
attempt("rowid", () => db.prepare("INSERT INTO t VALUES (4)").run().lastInsertRowid);
attempt("pragma", () => db.pragma("user_version", { simple: true }));
attempt("iterate", () => [...(db.prepare(first).pluck().iterate() as any)].map(show));
attempt("off", () => isDatabase(db.defaultSafeIntegers(false)));
attempt("prepared after off", () => db.prepare(first).pluck().get());
attempt("rowid after off", () => db.prepare("INSERT INTO t VALUES (5)").run().lastInsertRowid);
for (const value of [undefined, null, 1, "true"]) {
  attempt(`defaultSafeIntegers(${value})`, () => any.defaultSafeIntegers(value));
  attempt(`unsafeMode(${value})`, () => any.unsafeMode(value));
}

// Outside unsafe mode, an iteration refuses writes and SQLite its own tables.
const insert = db.prepare("INSERT INTO t VALUES (?)");
const calls = (label: string) => {
  const rows: any = db.prepare("SELECT v FROM t WHERE v < 3 ORDER BY v").iterate();
  rows.next();
  attempt(`${label}: run`, () => insert.run(9).changes);
  attempt(`${label}: exec`, () => isDatabase(db.exec("DELETE FROM t WHERE v = 9")));
  attempt(`${label}: pragma`, () => db.pragma("user_version", { simple: true }));
  attempt(`${label}: serialize`, () => db.serialize());
  attempt(`${label}: loadExtension`, () => any.loadExtension("no-such-file"));
  attempt(`${label}: close`, () => db.close());
  attempt(`${label}: defaultSafeIntegers`, () => isDatabase(db.defaultSafeIntegers(false)));
  attempt(`${label}: next`, () => rows.next());
  rows.return();
};
const schema = () => db.exec("UPDATE sqlite_schema SET sql = sql WHERE name = 't'");
calls("safe");
attempt("writable_schema", () => (db.pragma("writable_schema = 1"), isDatabase(schema())));
attempt("unsafeMode", () => isDatabase(db.unsafeMode()));
calls("unsafe");
attempt("writable_schema", () => (db.pragma("writable_schema = 1"), isDatabase(schema())));
attempt("unsafeMode off", () => isDatabase(db.unsafeMode(false)));
calls("safe again");

const image = db.serialize();
console.log(Buffer.isBuffer(image), image.toString("latin1", 0, 15), image.length % 512);
console.log(image.length / Number(db.pragma("page_size", { simple: true })) === db.pragma("page_count", { simple: true }));
console.log(image.equals(db.serialize({ attached: "main" })), image.equals(any.serialize(null)));
db.exec("ATTACH ':memory:' AS other; CREATE TABLE other.o (v); INSERT INTO other.o VALUES ('attached text')");
console.log(db.serialize({ attached: "other" }).includes("attached text"), db.serialize().includes("attached text"));
attempt("empty database", () => new Database(":memory:").serialize());
attempt("no such database", () => db.serialize({ attached: "missing" }));
attempt("attached: 1", () => any.serialize({ attached: 1 }));
attempt("attached: ''", () => db.serialize({ attached: "" }));
attempt("attached: undefined", () => any.serialize({ attached: undefined }));
attempt("serialize(1)", () => any.serialize(1));

const code = (label: string, call: () => unknown) => {
  try {
    call();
    console.log(label, "returned");
  } catch (error: any) {
    // The message comes from the system's loader.
    console.log(label, error.name, error.code, error.message.includes("not authorized"));
  }
};
code("missing extension", () => db.loadExtension("./no-such-extension"));
code("missing extension, entry point", () => any.loadExtension("./no-such-extension", "init"));
attempt("loadExtension()", () => any.loadExtension());
attempt("loadExtension(1)", () => any.loadExtension(1));
attempt("loadExtension('x', 1)", () => any.loadExtension("x", 1));
attempt("loadExtension('x', undefined)", () => any.loadExtension("x", undefined));
attempt("load_extension() in SQL", () => db.prepare("SELECT load_extension('x')").get());

console.log(typeof any.serialize, typeof any.unsafeMode, typeof any.defaultSafeIntegers, typeof any.loadExtension);
db.close();
attempt("closed: defaultSafeIntegers", () => isDatabase(db.defaultSafeIntegers()));
attempt("closed: unsafeMode", () => db.unsafeMode());
attempt("closed: serialize", () => db.serialize());
attempt("closed: loadExtension", () => db.loadExtension("x"));
