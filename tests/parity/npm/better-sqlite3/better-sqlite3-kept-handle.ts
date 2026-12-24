// A database made on first use and kept: every later call returns the same
// handle. The constructor's result must never be taken for `undefined`.
import Database from "better-sqlite3";

let db: any;
let opened = 0;
function getDb(): any {
  if (!db) {
    db = new Database(":memory:");
    opened++;
  }
  return db;
}
getDb().exec("create table t (a integer)");
getDb().prepare("insert into t values (?)").run(7);
console.log("rows", getDb().prepare("select a from t").all().length, "opened", opened);

class Repo {
  private conn: any = null;
  opens = 0;
  open(): any {
    if (this.conn === null) {
      this.conn = new Database(":memory:");
      this.opens++;
    }
    return this.conn;
  }
}
const repo = new Repo();
const first = repo.open();
console.log("repo", repo.open() === first, repo.open() !== null, repo.opens);
