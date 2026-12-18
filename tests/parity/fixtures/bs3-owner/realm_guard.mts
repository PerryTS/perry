import Database, { SqliteError } from "better-sqlite3";
import * as bs from "better-sqlite3";

const db = new Database(":memory:");
const st = db.prepare("select 1");
const sym = Object.getOwnPropertySymbols(db)[0];
const core = db[sym];

function show(owner, obj) {
    for (const k of Reflect.ownKeys(obj)) {
        const d = Object.getOwnPropertyDescriptor(obj, k);
        const attr = (d.writable ? 1 : 0) + (d.enumerable ? 2 : 0) + (d.configurable ? 4 : 0);
        const f = d.get || d.value;
        console.log("key", owner, String(k), d.get ? "get" : "data", attr);
        if (typeof f === "function") {
            let ctor = true;
            try { Reflect.construct(Object, [], f); } catch { ctor = false; }
            console.log("fn", owner, String(k), f.length, ctor, JSON.stringify(f.name));
            if (owner !== "module" && k !== "constructor" && k !== "SqliteError") {
                for (const prop of Reflect.ownKeys(f)) {
                    const fd = Object.getOwnPropertyDescriptor(f, prop);
                    const flags = (fd.writable ? 1 : 0) + (fd.enumerable ? 2 : 0) + (fd.configurable ? 4 : 0);
                    console.log("body", owner, String(k), String(prop), fd.get ? "get" : "data", flags);
                }
            }
        }
    }
}
show("Database", Database);
show("Database.prototype", Database.prototype);
show("db", db);
show("Statement", st.constructor);
show("Statement.prototype", Object.getPrototypeOf(st));
show("st", st);
show("Core", core.constructor);
show("Core.prototype", Object.getPrototypeOf(core));
show("core", core);
show("SqliteError", SqliteError);
show("SqliteError.prototype", SqliteError.prototype);
show("module", bs);
console.log("links", bs.default === Database, bs.SqliteError === SqliteError,
    Database.SqliteError === SqliteError, Object.getPrototypeOf(SqliteError) === Error,
    Object.getPrototypeOf(SqliteError.prototype) === Error.prototype,
    Object.getPrototypeOf(db) === Database.prototype, st.database === db,
    db.constructor === Database, st.constructor.prototype === Object.getPrototypeOf(st),
    core.constructor.prototype === Object.getPrototypeOf(core));
const other = Database(":memory:");
console.log("symbol", sym === Object.getOwnPropertySymbols(other)[0], sym.description === undefined,
    db[sym] !== other[sym], Object.getOwnPropertyDescriptor(db, sym).writable === false);
other.close();
db.close();
