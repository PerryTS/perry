const D = require("better-sqlite3");
const copy = D;
console.log(typeof D, D === require("better-sqlite3"), D.default === undefined);
function factory(C) { return new C(":memory:"); }
const db = factory(copy);
console.log(db instanceof D, db.prepare("select 19 as n").get().n);
console.log(D.SqliteError === require("better-sqlite3").SqliteError);
function local(D) { return new D().n; }
class Own { constructor() { this.n = 7; } }
console.log(local(Own));
db.close();
