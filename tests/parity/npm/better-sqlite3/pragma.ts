// `db.pragma()` runs the pragma and returns its rows, or one value with
// `{ simple: true }`.
import Database from "better-sqlite3";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = mkdtempSync(join(tmpdir(), "better-pragma-"));
const file = join(dir, "a.db");
const db = new Database(file);
const attempt = (label: string, call: () => unknown) => {
  try {
    console.log(label, JSON.stringify(call()));
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};

attempt("set wal", () => db.pragma("journal_mode = WAL"));
attempt("get wal", () => db.pragma("journal_mode", { simple: true }));
db.exec("CREATE TABLE t (a INTEGER PRIMARY KEY, b TEXT DEFAULT 'x')");
console.log("wal file", existsSync(file + "-wal"));
attempt("set version", () => db.pragma("user_version = 7"));
attempt("get version", () => db.pragma("user_version", { simple: true }));
attempt("rows", () => db.pragma("user_version"));
attempt("table_info", () => db.pragma("table_info(t)"));
attempt("first column", () => db.pragma("table_info(t)", { simple: true }));
attempt("no rows", () => db.pragma("table_info(none)"));
attempt("no row", () => String(db.pragma("table_info(none)", { simple: true })));
attempt("simple false", () => db.pragma("user_version", { simple: false }));
attempt("null options", () => db.pragma("user_version", null as any));

attempt("foreign keys by default", () => db.pragma("foreign_keys", { simple: true }));
db.exec("CREATE TABLE child (t_id REFERENCES t (a))");
attempt("enforced", () => db.exec("INSERT INTO child VALUES (9)"));
db.pragma("foreign_keys = OFF");
attempt("not enforced", () => db.exec("INSERT INTO child VALUES (9)") === db);
db.pragma("foreign_keys = ON");
attempt("on", () => db.pragma("foreign_keys", { simple: true }));
attempt("defensive", () => db.pragma("writable_schema = ON") && db.pragma("writable_schema", { simple: true }));

attempt("syntax", () => db.pragma("table_info("));
attempt("two statements", () => db.pragma("user_version; DROP TABLE t"));
attempt("no source", () => (db as any).pragma());
attempt("number source", () => db.pragma(5 as any));
attempt("string options", () => db.pragma("user_version", "9" as any));
attempt("simple 1", () => db.pragma("user_version", { simple: 1 } as any));

const erased: any = db;
const source = ["user", "version"].join("_");
attempt("untyped", () => erased.pragma(source, { simple: true }));
const { pragma } = { pragma: erased.pragma.bind(erased) };
attempt("as a value", () => [typeof erased.pragma, pragma("user_version")]);
db.close();
attempt("closed", () => db.pragma("user_version"));
rmSync(dir, { recursive: true });
