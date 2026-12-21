import Database, { SqliteError } from "better-sqlite3";
import * as ns from "better-sqlite3";

const proto = Database.prototype;
const a = new Database(":memory:");
const b = Database(":memory:");
console.log(a instanceof Database, b instanceof Database, a.constructor === Database);
console.log(ns.default === Database, ns.SqliteError === SqliteError, Database.SqliteError === SqliteError);
console.log(Object.getPrototypeOf(a) === proto, a.prepare === b.prepare);
console.log(Reflect.ownKeys(a).map(String).join(","));
for (const name of Object.keys(a)) {
    const desc = Object.getOwnPropertyDescriptor(a, name)!;
    console.log(name, desc.enumerable, desc.configurable, desc.set === undefined,
        desc.get === Object.getOwnPropertyDescriptor(b, name)!.get);
}
const stmt = a.prepare("select 23 as n");
console.log(Reflect.ownKeys(stmt).map(String).join(","));
console.log(stmt instanceof stmt.constructor, stmt.database === a, stmt.get().n);
const sd = Object.getOwnPropertyDescriptor(stmt, "source")!;
console.log(sd.writable, sd.enumerable, sd.configurable);
const pd = Object.getOwnPropertyDescriptor(proto, "prepare")!;
console.log(pd.writable, pd.enumerable, pd.configurable, pd.value.length);
const p = a.prepare;
console.log(p.call(b, "select 11 as n").get().n);
try { p.call({}, "select 1"); } catch (e) { console.log(e instanceof TypeError); }
const saved = a.prepare;
a.prepare = () => ({ get: () => ({ n: 64 }) });
console.log(a.prepare("select 1 as n").get().n);
delete a.prepare;
console.log(a.prepare === saved);
const sp = Object.getPrototypeOf(stmt);
const get = sp.get;
function replace() { sp.get = () => ({ n: 89 }); return 31; }
const bound = a.prepare("select ? as n");
console.log(bound.get(replace()).n, stmt.get().n);
sp.get = get;
class Child extends Database {
    label = "child";
    constructor() { super(":memory:"); }
}
const child = new Child();
console.log(child instanceof Child, child instanceof Database, child.label,
    Object.getPrototypeOf(Child) === Database, Object.getPrototypeOf(Child.prototype) === proto);
console.log(child.prepare("select 42 as n").get().n);
child.close();
a.close();
b.close();
