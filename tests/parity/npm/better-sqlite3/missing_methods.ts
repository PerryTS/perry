// A method that Perry does not have throws when called, and reads as undefined.
// The expected output is committed: better-sqlite3 has all of these.
import Database from "better-sqlite3";

const db = new Database(":memory:");
const statement = db.prepare("SELECT 1");
const attempt = (label: string, call: () => unknown) => {
  try {
    call();
    console.log(label, "returned");
  } catch (error: any) {
    console.log(label, error.name, error.message);
  }
};
attempt("typed", () => db.transaction(() => 1));
attempt("typed", () => db.function("one", () => 1));
attempt("typed", () => statement.pluck());

const database: any = db;
attempt(typeof database.transaction, () => database.transaction(() => 1));
attempt(typeof database.explain, () => database.explain("SELECT 1"));
attempt(typeof database.backup, () => database.backup("no-directory/x.db"));
attempt(typeof database.serialize, () => database.serialize());
attempt(typeof database.function, () => database.function("one", () => 1));
attempt(typeof database.aggregate, () => database.aggregate("one", {}));
attempt(typeof database.table, () => database.table("one", {}));
attempt(typeof database.loadExtension, () => database.loadExtension("x"));
attempt(typeof database.defaultSafeIntegers, () => database.defaultSafeIntegers());
attempt(typeof database.unsafeMode, () => database.unsafeMode());

const prepared: any = statement;
attempt(typeof prepared.iterate, () => prepared.iterate());
attempt(typeof prepared.bind, () => prepared.bind());
attempt(typeof prepared.pluck, () => prepared.pluck());
attempt(typeof prepared.expand, () => prepared.expand());

database.table = () => "own";
console.log(database.table());
