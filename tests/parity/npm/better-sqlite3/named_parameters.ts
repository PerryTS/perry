// Named parameters with each prefix, alone and beside positional ones, and the
// error of each binding that the package refuses.
import Database from "better-sqlite3";

const db = new Database(":memory:");
db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY, a, b)");
const attempt = (label: string, call: () => unknown) => {
  try {
    console.log(label, JSON.stringify(call()));
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};

for (const prefix of ["@", ":", "$"]) {
  const insert = db.prepare(`INSERT INTO t (a, b) VALUES (${prefix}a, ${prefix}b)`);
  attempt(`insert ${prefix}`, () => insert.run({ a: `with ${prefix}`, b: 2 }));
  const query = db.prepare(`SELECT ${prefix}a AS a, ${prefix}b AS b`);
  attempt(`get ${prefix}`, () => query.get({ a: "x", b: null }));
  attempt(`all ${prefix}`, () => query.all({ b: 1.5, a: "y", unused: 1 }));
}
attempt("stored", () => db.prepare("SELECT * FROM t").all());

const one = db.prepare("SELECT @a AS a");
attempt("prefix in the key", () => one.get({ "@a": 1 }));
attempt("missing", () => one.get({ b: 1 }));
attempt("present and undefined", () => one.get({ a: undefined }));
attempt("no arguments", () => one.get());
attempt("positional value", () => one.get(1));
attempt("two objects", () => one.get({ a: 1 }, { a: 2 }));
attempt("no prototype", () => one.get(Object.assign(Object.create(null), { a: 3 })));
attempt("inherited", () => one.get(Object.create({ a: 1 })));
class Row {
  a = 1;
}
attempt("class instance", () => one.get(new Row() as any));
attempt("repeated name", () => db.prepare("SELECT @a AS x, @a AS y").get({ a: 4 }));
attempt("same name, two prefixes", () => db.prepare("SELECT @a AS x, $a AS y").get({ a: 5 }));

const mixed = db.prepare("SELECT ? AS p, @a AS a, ? AS q");
attempt("mixed, object last", () => mixed.get(1, 2, { a: 3 }));
attempt("mixed, object first", () => mixed.get({ a: 3 }, 1, 2));
attempt("mixed, array", () => mixed.get([1, 2], { a: 3 }));
attempt("mixed, too few", () => mixed.get(1, { a: 3 }));
attempt("mixed, too many", () => mixed.get(1, 2, 3, { a: 3 }));

const positional = db.prepare("SELECT ? AS a, ? AS b, ? AS c");
attempt("array", () => positional.get([1, "two", 3n]));
attempt("two arrays and a value", () => positional.get([1], 2, [3]));
attempt("empty array", () => positional.get([], 1, 2, 3));
attempt("short array", () => positional.get([1, 2]));
attempt("long array", () => positional.get([1, 2, 3, 4]));
attempt("nested array", () => positional.get([[1], 2, 3] as any));
attempt("object for ?", () => positional.get({ a: 1 }));
attempt("object with no named", () => positional.get(1, 2, 3, {}));
attempt("numbered", () => db.prepare("SELECT ?1 AS a").get({ 1: 5 }));
attempt("numbered, positional", () => db.prepare("SELECT ?1 AS a").get(5));

for (const value of [true, false, Symbol("s"), () => 1] as any[]) {
  attempt(`${typeof value} positional`, () => db.prepare("SELECT ? AS a").get(value));
  attempt(`${typeof value} named`, () => one.get({ a: value }));
}
attempt("throwing getter", () =>
  one.get({
    get a(): number {
      throw new RangeError("from the getter");
    },
  }),
);
attempt("after a refusal", () => one.get({ a: "fine" }));
const add = db.prepare("INSERT INTO t (a, b) VALUES (@a, @b)");
attempt("refused insert", () => add.run({ a: 1, b: true } as any));
attempt("rows", () => db.prepare("SELECT count(*) AS n FROM t").get());
