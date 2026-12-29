// Database.function: a SQL function that calls JS.
import Database from "better-sqlite3";

const db = new Database(":memory:");
const any: any = db;
const show = (value: any): string =>
  JSON.stringify(value, (_, v) => (typeof v === "bigint" ? `${v}n` : v)) ?? "undefined";
const attempt = (label: string, call: () => unknown) => {
  try {
    console.log(label, show(call()));
  } catch (error: any) {
    console.log(label, error?.name, error?.code, error?.message ?? show(error));
  }
};
const one = (sql: string, ...values: any[]) => db.prepare(sql).pluck().get(...values);
const isDatabase = (value: unknown) => value === db;

// Values in both directions.
attempt("returns the database", () => isDatabase(db.function("plus", (a: any, b: any) => a + b)));
attempt("plus", () => one("SELECT plus(1, 2)"));
attempt("name in other case", () => one("SELECT PLUS('a', 'b')"));
let seen: any[] = [];
db.function("see", { varargs: true }, function (this: any, ...args: any[]) {
  seen = args.map((v) => (Buffer.isBuffer(v) ? `Buffer ${v.toString("hex")}` : `${typeof v} ${v}`));
  seen.push(this === undefined);
  return args.length;
});
attempt("see", () => one("SELECT see(1, 2.5, 'text', x'00ff', NULL, 9007199254740993, '', x'')"));
console.log(show(seen));
attempt("no arguments", () => one("SELECT see()"));
attempt("bound", () => one("SELECT see(?, ?)", 1, "a longer string"));
console.log(show(seen));
let result: any;
db.function("give", () => result);
for (const value of [1, 1.5, -0, NaN, "", "longer text é", 7n, null, undefined, Buffer.from("ab"), new Uint8Array(0)]) {
  result = value;
  attempt("give", () => db.prepare("SELECT typeof(give()) AS type, quote(give()) AS value").get());
}
for (const value of [true, {}, [], () => 1, Symbol("s"), 2n ** 63n, new Date(0)]) {
  result = value;
  attempt("bad value", () => one("SELECT give()"));
}

// Arity and overloads.
db.function("arity", (a: any) => "one");
db.function("arity", (a: any, b: any) => "two");
attempt("overload", () => db.prepare("SELECT arity(1) AS a, arity(1, 2) AS b").get());
attempt("wrong count", () => one("SELECT arity()"));
db.function("arity", (a: any) => "replaced");
attempt("replaced", () => one("SELECT arity(1)"));

// Safe integers.
const kind = (v: any) => typeof v;
db.function("kind", kind);
db.function("safe_kind", { safeIntegers: true }, kind);
db.defaultSafeIntegers();
db.function("default_kind", kind);
db.function("unsafe_kind", { safeIntegers: false }, kind);
db.defaultSafeIntegers(false);
attempt("integers", () => db.prepare("SELECT kind(1) a, safe_kind(1) b, default_kind(1) c, unsafe_kind(1) d").get());

// Deterministic and direct-only functions.
let calls = 0;
db.function("steady", { deterministic: true }, (v: any) => (calls++, v * 2));
db.function("direct", { directOnly: true }, () => 1);
db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY, v INTEGER); CREATE INDEX double_v ON t (steady(v))");
db.exec("INSERT INTO t (v) VALUES (1), (2), (3)");
attempt("index", () => [db.prepare("SELECT v FROM t WHERE steady(v) = 4").pluck().all(), calls > 0]);
attempt("index on plus", () => db.exec("CREATE INDEX no ON t (plus(v, 1))"));
db.exec("CREATE VIEW direct_view AS SELECT direct() AS v");
attempt("direct", () => one("SELECT direct()"));
attempt("direct in a view", () => one("SELECT v FROM direct_view"));

// What a function throws leaves the call that runs the SQL.
const thrown = new TypeError("thrown in SQL");
let what: any = thrown;
db.function("fail", (v: any) => {
  if (v === 2) throw what;
  return v;
});
const same = (label: string, call: () => unknown) => {
  try {
    call();
    console.log(label, "returned");
  } catch (error) {
    console.log(label, error === thrown);
  }
};
const select = "SELECT fail(v) FROM t ORDER BY id";
same("get", () => db.prepare("SELECT fail(2)").get());
same("all", () => db.prepare(select).all());
same("run", () => db.prepare("UPDATE t SET v = fail(v) + 10").run());
same("exec", () => db.exec("UPDATE t SET v = fail(v) + 10"));
same("transaction", () => db.transaction(() => db.prepare("UPDATE t SET v = fail(v) + 10").run())());
attempt("unchanged", () => [db.prepare("SELECT v FROM t").pluck().all(), db.inTransaction]);
const rows: any[] = [];
same("iterate", () => {
  for (const row of db.prepare(select).pluck().iterate()) rows.push(row);
});
attempt("rows before", () => rows);
for (const value of [undefined, null, "text", 5]) {
  what = value;
  attempt("throws a value", () => db.prepare(select).all());
}
attempt("after a throw", () => one("SELECT plus(1, 1)"));
attempt("SQL error after a throw", () => db.exec("SELECT nothing"));

// The database is busy during the call.
let inside: () => unknown = () => null;
db.function("inside", () => show(inside()));
const reader = db.prepare("SELECT inside()").pluck();
const trying: [string, () => unknown][] = [
  ["prepare", () => db.prepare("SELECT 1")],
  ["exec", () => db.exec("SELECT 1")],
  ["pragma", () => db.pragma("user_version")],
  ["close", () => db.close()],
  ["function", () => db.function("x", () => 1)],
  ["serialize", () => db.serialize()],
  ["same statement", () => reader.get()],
  ["other statement", () => db.prepare("SELECT 1")],
  ["raw", () => reader.raw()],
  ["properties", () => [db.open, db.inTransaction, reader.busy, reader.reader, db.name]],
  ["defaultSafeIntegers", () => isDatabase(db.defaultSafeIntegers(false))],
  ["unsafeMode", () => isDatabase(db.unsafeMode(false))],
  ["other database", () => {
    const other = new Database(":memory:");
    other.function("plus", (a: any, b: any) => a * b);
    return other.prepare("SELECT plus(3, 4) AS v").get();
  }],
];
for (const [label, call] of trying) {
  inside = call;
  attempt(label, () => reader.get());
  attempt(`${label}, iterating`, () => [...(reader.iterate() as any)]);
}
// SQLite can call a deterministic function when it compiles the statement.
db.function("compiled", { deterministic: true }, (v: any) => (db.inTransaction ? 1 : 0) + (db.unsafeMode(false) === db ? v : 9));
db.exec("ANALYZE");
attempt("constant", () => db.prepare("SELECT v FROM t WHERE v < compiled(3) ORDER BY v").pluck().all());

// The functions and their values survive collections.
const keep = "x".repeat(20);
db.function("text", (v: any) => {
  const parts: string[] = [];
  for (let i = 0; i < 200; i++) parts.push(`${keep}${v}${i}`);
  return parts[199];
});
let wrong = 0;
for (let round = 0; round < 50; round++) {
  const all: any = db.prepare("SELECT value, text(value) AS t FROM json_each('[1,2,3,4,5,6,7,8,9,10]')").all();
  for (const row of all) if (row.t !== `${keep}${row.value}199`) wrong++;
}
console.log("wrong", wrong);

// Arguments of the call.
const withLength = (length: any) => Object.defineProperty(() => 1, "length", { value: length });
attempt("no name", () => any.function());
attempt("no function", () => any.function("f"));
attempt("options, no function", () => any.function("f", {}));
attempt("options 1", () => any.function("f", 1, () => 1));
attempt("options null", () => isDatabase(any.function("f", null, () => 1)));
attempt("empty name", () => any.function("", () => 1));
for (const option of ["safeIntegers", "deterministic", "directOnly", "varargs"]) {
  attempt(option, () => any.function("f", { [option]: 1 }, () => 1));
  attempt(`${option}: undefined`, () => any.function("f", { [option]: undefined }, () => 1));
}
for (const length of [100, 101, -1, 1.5, "1", NaN, Infinity]) {
  attempt(`length ${length}`, () => isDatabase(any.function("f", withLength(length))));
}
attempt("length with varargs", () => isDatabase(any.function("f", { varargs: true }, withLength(101))));
attempt("long name", () => any.function("x".repeat(300), () => 1));
attempt("getter throws", () => any.function("f", { get deterministic() { throw new RangeError("mine"); } }, () => 1));
const open: any = db.prepare("SELECT 1").iterate();
attempt("while iterating", () => db.function("f", () => 1));
open.return();
console.log(typeof any.function);
db.close();
attempt("closed", () => db.function("f", () => 1));
