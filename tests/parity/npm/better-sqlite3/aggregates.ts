// Database.aggregate: an aggregate or a window function that calls JS.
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
db.exec("CREATE TABLE t (g TEXT, v INTEGER); INSERT INTO t VALUES ('a', 1), ('a', 2), ('b', 3), ('b', 4), ('c', 5)");
const get = (sql: string) => db.prepare(sql).pluck().get();
const all = (sql: string) => db.prepare(sql).pluck().all();

attempt("returns the database", () => any.aggregate("total", { start: 0, step: (a: any, v: any) => a + v }) === db);
attempt("total", () => get("SELECT total(v) FROM t"));
attempt("groups", () => all("SELECT total(v) FROM t GROUP BY g"));
attempt("no rows", () => get("SELECT total(v) FROM t WHERE v > 9"));
attempt("not a window function", () => all("SELECT total(v) OVER () FROM t"));

let starts = 0;
db.aggregate("list", {
  start: () => (starts++, []),
  step: (list: any, v: any) => {
    list.push(v);
  },
  result: (list: any) => list.join("-"),
});
attempt("list", () => db.prepare("SELECT g, list(v) AS l, list(v * 2) AS m FROM t GROUP BY g").all());
console.log("starts", starts);
attempt("list, no rows", () => get("SELECT list(v) FROM t WHERE v > 9"));
attempt("distinct, filter", () => get("SELECT list(DISTINCT v / 2) FILTER (WHERE v < 5) FROM t"));

db.aggregate("no_start", { step: (a: any, v: any) => [a, v].join("|") });
attempt("no start", () => get("SELECT no_start(v) FROM t"));
attempt("no start, no rows", () => get("SELECT no_start(v) FROM t WHERE v > 9"));
db.aggregate("kept", { start: 1, step: (a: any, v: any) => undefined });
attempt("undefined keeps the value", () => get("SELECT kept(v) FROM t"));
db.aggregate("nulls", { start: 1, step: (a: any, v: any) => null });
attempt("null replaces it", () => get("SELECT nulls(v) FROM t"));
db.aggregate("undefined_start", { start: undefined, step: () => undefined, result: (a: any) => typeof a });
attempt("undefined start", () => get("SELECT undefined_start() FROM t"));
db.aggregate("counted", { start: 0, step: (a: any) => a + 1 });
attempt("no parameters", () => get("SELECT counted() FROM t"));
attempt("one too many", () => get("SELECT counted(v) FROM t"));
db.aggregate("various", { start: 0, varargs: true, step: (a: any, ...rest: any[]) => a + rest.length });
attempt("varargs", () => get("SELECT various(v, v, v) FROM t"));

const kind = { start: "", step: (a: any, v: any) => a + typeof v };
db.aggregate("kind", kind);
db.aggregate("safe_kind", { ...kind, safeIntegers: true });
db.defaultSafeIntegers();
db.aggregate("default_kind", kind);
db.defaultSafeIntegers(false);
attempt("integers", () => db.prepare("SELECT kind(v) a, safe_kind(v) b, default_kind(v) c FROM t WHERE v = 1").get());

const order: string[] = [];
db.aggregate("slide", {
  start: () => (order.push("start"), 0),
  step: (a: any, v: any) => (order.push(`+${v}`), a + v),
  inverse: (a: any, v: any) => (order.push(`-${v}`), a - v),
  result: (a: any) => (order.push(`=${a}`), a),
});
const over = "OVER (ORDER BY v ROWS BETWEEN 1 PRECEDING AND 1 FOLLOWING) FROM t";
attempt("window", () => all(`SELECT slide(v) ${over}`));
console.log(order.join(" "));
order.length = 0;
attempt("as an aggregate", () => all("SELECT slide(v) FROM t GROUP BY g"));
console.log(order.join(" "));
attempt("partitions", () => all("SELECT slide(v) OVER (PARTITION BY g ORDER BY v) FROM t"));
const windowed: any = db.prepare(`SELECT slide(v) ${over}`).pluck().iterate();
attempt("first row", () => windowed.next());
attempt("return", () => windowed.return());

// A throw ends the statement: the methods are not called for it again.
let where = "";
const log: string[] = [];
const part = (name: string, value: (a: any, v: any) => any) => (a: any, v: any) => {
  log.push(name);
  if (where === name) throw new RangeError(`in ${name}`);
  return value(a, v);
};
db.aggregate("broken", {
  start: part("start", () => 0) as any,
  step: part("step", (a, v) => a + v),
  inverse: part("inverse", (a, v) => a - v),
  result: part("result", (a) => a) as any,
});
for (const name of ["", "start", "step", "inverse", "result"]) {
  where = name;
  for (const sql of ["SELECT broken(v) FROM t", `SELECT broken(v) ${over}`, "SELECT broken(v) FROM t WHERE v > 9"]) {
    log.length = 0;
    attempt(`throws in ${name || "none"}`, () => all(sql));
    console.log(log.join(" "));
  }
  log.length = 0;
  attempt("next to another", () => db.prepare("SELECT broken(v) AS a, broken(-v) AS b, total(v) AS c FROM t").get());
  console.log(log.join(" "));
}
db.aggregate("bad", { start: 0, step: (a: any, v: any) => a, result: () => ({}) as any });
attempt("bad value", () => get("SELECT bad(v) FROM t"));
db.aggregate("big", { start: 0, step: (a: any, v: any) => a, result: () => 2n ** 64n });
attempt("big value", () => get("SELECT big(v) FROM t"));
db.aggregate("busy", { start: 0, step: (a: any, v: any) => db.prepare("SELECT 1") });
attempt("busy", () => get("SELECT busy(v) FROM t"));
attempt("after", () => get("SELECT total(v) FROM t"));

// The accumulators survive collections.
db.aggregate("texts", {
  start: () => [],
  step: (list: any, v: any) => {
    for (let i = 0; i < 100; i++) list[v] = `${"y".repeat(20)}${v}.${i}`;
    return list;
  },
  result: (list: any) => list.join(","),
});
let wrong = 0;
const expected = [1, 2, 3, 4, 5].map((v) => `${"y".repeat(20)}${v}.99`).join(",");
for (let round = 0; round < 50; round++) if (get("SELECT texts(v) FROM t") !== `,${expected}`) wrong++;
console.log("wrong", wrong);

const step = () => 1;
attempt("no name", () => any.aggregate());
attempt("no options", () => any.aggregate("f"));
attempt("options null", () => any.aggregate("f", null));
attempt("options function", () => any.aggregate("f", step));
attempt("empty name", () => any.aggregate("", { step }));
attempt("no step", () => any.aggregate("f", {}));
attempt("step null", () => any.aggregate("f", { step: null }));
for (const option of ["step", "inverse", "result", "safeIntegers", "deterministic", "directOnly", "varargs"]) {
  attempt(option, () => any.aggregate("f", { step, [option]: 1 }));
}
const withLength = (length: any) => Object.defineProperty(() => 1, "length", { value: length });
for (const length of [101, 102, -1]) {
  attempt(`step ${length}`, () => any.aggregate("f", { step: withLength(length) }) === db);
  attempt(`inverse ${length}`, () => any.aggregate("f", { step, inverse: withLength(length) }) === db);
}
console.log(typeof any.aggregate);
db.close();
attempt("closed", () => any.aggregate("f", { step }));
