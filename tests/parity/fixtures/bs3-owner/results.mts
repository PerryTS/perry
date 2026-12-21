import D from "better-sqlite3";
const db = new D(":memory:");
db.exec("create table t(a)");
const put = db.prepare("insert into t values (?)").safeIntegers();
const result = put.run(42);
console.log(Object.keys(result).join(","), result.changes, typeof result.lastInsertRowid, String(result.lastInsertRowid));
console.log(Object.getPrototypeOf(result) === Object.prototype);
for (const k of Object.keys(result)) {
    const d = Object.getOwnPropertyDescriptor(result,k)!;
    console.log(d.writable,d.enumerable,d.configurable);
}
console.log(db.prepare("create table u(b)").run().changes);
console.log(db.prepare("update t set a = 34 returning a").run().changes);
const query = db.prepare("select a as x, a + 1 as x, a as '1', 4 as '__proto__' from t");
const row = query.get();
console.log(Object.keys(row).join(","),row.x, row[1],Object.getPrototypeOf(row) === Object.prototype);
console.log(query.get() !== row);
let side = 0;
function more() { ++side; }
console.log(query.raw(false,more()) === query,side);
try { query.safeIntegers(undefined); } catch (e) { console.log(e instanceof TypeError); }
console.log(query.safeIntegers() === query,typeof query.get().x);
db.close();
console.log(query.raw() === query);
const db2 = new D(":memory:");
db2.exec("create table a(n); insert into a values (1)");
const schema = db2.prepare("select * from a");
console.log(Object.keys(schema.get()).join(","));
db2.exec("alter table a add column b default 7");
console.log(Object.keys(schema.get()).join(","),schema.get().b);
const real = db2[Object.getOwnPropertySymbols(db2)[0]];
const fake = new D(":memory:");
const forwarded = real.prepare("select 1 as v", fake, false, false);
console.log(forwarded.database === fake);
fake.close();
console.log(forwarded.get().v, forwarded.busy);
db2.close();
try { forwarded.get(); } catch (e) { console.log(e instanceof TypeError); }
