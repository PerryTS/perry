// pluck, expand, raw and bind: how they shape rows, how they replace each
// other, and which calls they refuse.
import Database from "better-sqlite3";

const db = new Database(":memory:");
db.exec(`CREATE TABLE a (id INTEGER, name TEXT); CREATE TABLE b (id INTEGER, note TEXT);
  INSERT INTO a VALUES (1, 'one'), (2, 'two'); INSERT INTO b VALUES (1, 'x'), (2, NULL)`);
const attempt = (label: string, call: () => unknown) => {
  try {
    console.log(label, JSON.stringify(call()));
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};

const join = db.prepare("SELECT a.*, b.*, 1 + 1 AS sum FROM a JOIN b USING (id) ORDER BY a.id");
const modes: any = join;
const show = (label: string) => {
  attempt(`${label} get`, () => join.get());
  attempt(`${label} all`, () => join.all());
  attempt(`${label} iterate`, () => [...join.iterate()]);
};
show("flat");
for (const mode of ["pluck", "expand", "raw"]) {
  console.log(mode, modes[mode]() === join);
  show(mode);
  modes[mode](false);
  show(`${mode} off`);
}
modes.raw();
modes.pluck();
attempt("raw then pluck", () => join.get());
modes.raw(false);
attempt("raw off leaves pluck", () => join.get());
modes.expand(true);
attempt("pluck then expand", () => join.get());
modes.expand(false);
attempt("then flat", () => join.get());
attempt("no row", () => db.prepare("SELECT 1 WHERE 0").pluck().get() ?? "undefined");

const writer: any = db.prepare("INSERT INTO a VALUES (?, ?)");
for (const mode of ["pluck", "expand", "raw"]) {
  attempt(`${mode} on a writer`, () => writer[mode]());
  for (const value of [1, "x", null, undefined])
    attempt(`${mode}(${value})`, () => typeof modes[mode](value));
}
attempt("safeIntegers", () => typeof modes.safeIntegers().pluck().get());
attempt("safeIntegers(1)", () => modes.safeIntegers(1));
modes.safeIntegers(false);

const bound: any = db.prepare("SELECT ? AS p, @a AS a");
console.log("bind", bound.bind(1, { a: 2 }) === bound);
attempt("get", () => bound.get());
attempt("all", () => bound.all());
attempt("iterate", () => [...bound.iterate()]);
attempt("get with a value", () => bound.get(1));
attempt("bind again", () => bound.bind(1, { a: 2 }));
const retry: any = db.prepare("SELECT ? AS p");
attempt("bind too many", () => retry.bind(1, 2));
attempt("bind after a refusal", () => retry.bind(3) === retry);
attempt("bound after a refusal", () => retry.get());
writer.bind(3, "three");
attempt("run", () => writer.run());
attempt("run again", () => writer.run());
attempt("rows", () => db.prepare("SELECT count(*) FROM a").pluck().get());
attempt("bind nothing", () => typeof db.prepare("SELECT 1").bind().get());

const calls: string[] = [];
let logging = false;
const logged: any = new Database(":memory:", {
  verbose: (sql: any) => {
    calls.push(sql);
    if (!logging) return;
    logging = false;
    for (const call of [() => logged.exec("SELECT 1"), () => logged.prepare("SELECT 1"), () => logged.close()])
      try {
        call();
        calls.push("ran");
      } catch (error: any) {
        calls.push(`${error.name} ${error.message}`);
      }
    throw new Error("from the logger");
  },
});
const query = logged.prepare("SELECT @a AS a");
logging = true;
attempt("logger", () => query.get({ a: "it's" }));
attempt("after the logger", () => query.get({ a: 1 }));
console.log(calls.join("\n"));
