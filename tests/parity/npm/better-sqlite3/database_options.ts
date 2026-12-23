// The options of `new Database()` decide how the file is opened, a failed open
// throws, and the properties tell how the database was opened, also once closed.
import Database from "better-sqlite3";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = mkdtempSync(join(tmpdir(), "better-options-"));
const file = join(dir, "a.db");
const missing = join(dir, "missing.db");
const attempt = (label: string, call: () => unknown) => {
  try {
    call();
    console.log(label, "returned");
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};
const rows = () => {
  const db = new Database(file);
  const n = (db.prepare("SELECT count(*) AS n FROM p").get() as any).n;
  db.close();
  return n;
};
const properties = (db: any) =>
  JSON.stringify([db.name === file, db.open, db.inTransaction, db.memory, db.readonly]);

const db = new Database(file);
db.exec("CREATE TABLE p (id INTEGER PRIMARY KEY)").exec("INSERT INTO p VALUES (1)");
console.log("created", properties(db), db.close() === db, properties(db), db.close() === db);
attempt("closed exec", () => db.exec("SELECT 1"));
attempt("closed pragma", () => db.pragma("user_version"));

const untyped: any = new Database(file);
console.log("untyped", untyped.close() === untyped, untyped.open);

const readonly = new Database(file, { readonly: true });
console.log("readonly", properties(readonly));
attempt("insert", () => readonly.prepare("INSERT INTO p VALUES (6)").run());
attempt("exec insert", () => readonly.exec("INSERT INTO p VALUES (7)"));
attempt("exec drop", () => readonly.exec("DROP TABLE p"));
attempt("pragma", () => readonly.pragma("user_version = 3"));
console.log("read", JSON.stringify(readonly.prepare("SELECT id FROM p").all()));
readonly.close();
console.log("rows", rows());

const options: any = { readonly: true };
const erased: any = new Database(file, options);
attempt("untyped insert", () => erased.prepare("INSERT INTO p VALUES (8)").run());
erased.close();
class Inherited {
  get readonly() {
    return true;
  }
}
const inherited = new Database(file, new Inherited() as any);
attempt("inherited option", () => inherited.exec("INSERT INTO p VALUES (9)"));
inherited.close();
console.log("rows", rows());

attempt("readonly, no file", () => new Database(missing, { readonly: true }));
attempt("fileMustExist, no file", () => new Database(missing, { fileMustExist: true }));
console.log("file created", existsSync(missing));
new Database(file, { fileMustExist: true, readonly: false }).close();
attempt("no directory", () => new Database(join(dir, "none", "x.db")));
attempt("a directory", () => new Database(dir));

const open = (value: any, path: any = ":memory:") => () => new Database(path, value).close();
attempt("null options", open(null));
attempt("number options", open(5));
attempt("function options", open(() => 1));
attempt("readOnly", open({ readOnly: true }));
attempt("memory", open({ memory: true }));
attempt("readonly memory", open({ readonly: true }));
attempt("readonly temporary", open({ readonly: true }, ""));
attempt("readonly 1", open({ readonly: 1 }));
attempt("readonly undefined", open({ readonly: undefined }));
attempt("fileMustExist string", open({ fileMustExist: "yes" }));
attempt("timeout -1", open({ timeout: -1 }));
attempt("timeout 1.5", open({ timeout: 1.5 }));
attempt("timeout string", open({ timeout: "1" }));
attempt("timeout 2 ** 31", open({ timeout: 2 ** 31 }));
attempt("verbose string", open({ verbose: "x" }));
attempt("verbose null", open({ verbose: null }));
attempt("journalFd", open({ journalFd: 3 }));
attempt("nativeBinding null", open({ nativeBinding: null }));
attempt("object path", open({}, {}));
attempt("boolean path", open({}, true));

for (const path of [":memory:", " :memory: ", "", null, undefined] as any[]) {
  const memory: any = new Database(path);
  console.log(JSON.stringify([memory.name, memory.memory, memory.readonly]));
  memory.close();
}

const holder = new Database(file);
holder.exec("BEGIN IMMEDIATE");
console.log("in transaction", properties(holder));
for (const timeout of [0, 300]) {
  const waiting = new Database(file, { timeout });
  const start = Date.now();
  attempt("locked", () => waiting.exec("INSERT INTO p VALUES (10)"));
  const waited = Date.now() - start;
  console.log("timeout", waiting.pragma("busy_timeout", { simple: true }), waited >= timeout, waited < timeout + 2000);
  waiting.close();
}
holder.exec("ROLLBACK").close();

const log: string[] = [];
const logged = new Database(":memory:", { verbose: (sql?: unknown) => log.push(String(sql)) });
logged.exec("CREATE TABLE v (a, b); -- made\nINSERT INTO v VALUES (1, 'x');");
const insert = logged.prepare("INSERT INTO v VALUES (?, ?)");
for (let i = 0; i < 3; i++) insert.run(i + 0.5, "it's " + i);
logged.prepare("SELECT * FROM v WHERE a > ?").all(1.5);
logged.prepare("SELECT 1").get();
logged.pragma("user_version");
logged.close();
console.log(JSON.stringify(log));
const refusing = new Database(":memory:", {
  verbose: () => {
    throw new RangeError("refused");
  },
});
attempt("a logger that throws", () => refusing.exec("CREATE TABLE r (a)"));
rmSync(dir, { recursive: true });
