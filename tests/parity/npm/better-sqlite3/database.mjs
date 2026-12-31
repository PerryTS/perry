// The npm original with its own addon: statements, transactions, functions, tables,
// backup and errors, in a folder with a non-ASCII name.
import Database from "better-sqlite3";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
const top = fs.mkdtempSync(path.join(os.tmpdir(), "q-")),
  d = path.join(top, "año nuevo");
fs.mkdirSync(d);
const f = path.join(d, "ñ 1.db");
const err = (g) => {
  try {
    console.log("no error", g());
  } catch (e) {
    console.log(e.constructor.name, e.code, e.message.replace(top, ""));
  }
};
const db = new Database(f);
db.pragma("journal_mode = WAL");
db.exec("create table t(a integer primary key, b unique)");
const ins = db.prepare("insert into t(b) values (?)");
console.log(ins.run("x"));
err(() => ins.run("x"));
const tx = db.transaction((n, bad) => {
  for (let i = 0; i < n; i++) ins.run("r" + i);
  if (bad) throw new RangeError("bad");
  return n;
});
err(() => tx(5, true));
console.log(db.prepare("select count(*) from t").pluck().get(), tx.immediate(100, false), db.inTransaction);
let k = 0;
for (const r of db.prepare("select * from t").iterate()) {
  if (k++ === 3) {
    err(() => db.exec("drop table t"));
    break;
  }
}
console.log(k);
db.function("boom", () => {
  throw new TypeError("inside");
});
err(() => db.prepare("select boom()").get());
db.function("cat", { varargs: true, deterministic: true }, (...a) => a.join("|"));
console.log(db.prepare("select cat(1,'ñ',null) c").get());
db.function("obj", () => ({}));
err(() => db.prepare("select obj()").get());
db.aggregate("mx", { start: null, step: (a, b) => (a === null || b > a ? b : a), result: (r) => "max " + r });
console.log(db.prepare("select mx(a) m from t").get());
db.table("seq", {
  columns: ["v"],
  parameters: ["n"],
  *rows(n) {
    for (let i = 0; i < n; i++) yield [i];
  },
});
console.log(db.prepare("select sum(v) s from seq(10)").get());
console.log(
  db.prepare("select a, typeof(a) ty from t limit 1").raw().get(),
  db.prepare("select a from t limit 1").safeIntegers().get(),
  db.prepare("select ? v").columns().length,
);
err(() => db.prepare("select ?").get());
err(() => db.prepare(""));
err(() => new Database(path.join(d, "none.db"), { fileMustExist: true }));
const ro = new Database(f, { readonly: true });
err(() => ro.exec("delete from t"));
ro.close();
const steps = [];
await db.backup(path.join(d, "é.db"), {
  progress: ({ remainingPages }) => {
    steps.push(remainingPages);
    return 2;
  },
});
console.log(steps.length > 1);
const b = new Database(path.join(d, "é.db"), { readonly: true });
console.log(b.prepare("select count(*) c from t").get());
b.close();
try {
  await db.backup(path.join(d, "none", "x"));
} catch (e) {
  console.log(e.name, e.message);
}
db.pragma("journal_mode = DELETE");
const c = new Database(db.serialize());
console.log(c.prepare("select count(*) c from t").get());
c.close();
for (let i = 0; i < 100; i++) {
  const x = new Database(f);
  x.prepare("select 1").get();
  x.close();
}
db.close();
err(() => db.prepare("select 1"));
console.log(fs.readdirSync(d));
fs.rmSync(top, { recursive: true });
console.log(fs.existsSync(top));
