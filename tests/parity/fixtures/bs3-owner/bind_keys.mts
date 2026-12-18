import D from "better-sqlite3";
const db = new D(":memory:");
const named = db.prepare("select @a as v");
const hidden = {};
Object.defineProperty(hidden, "a", { value: 42, enumerable: false });
console.log("hidden data", named.get(hidden).v);

const read = db.prepare("select $a as v");
for (const enumerable of [true, false]) {
    let calls = 0;
    const params = {};
    Object.defineProperty(params, "a", {
        enumerable,
        get() { return 10 + ++calls; },
    });
    console.log("getter", enumerable, read.get(params).v, calls);
    console.log("getter", enumerable, read.get(params).v, calls);
}

try {
    console.log("inherited", named.get(Object.create({ a: 1 })).v);
} catch (err) {
    console.log(err.constructor.name, err.message);
}

// A null-prototype parent passes the addon's plain-object check.
const parent = Object.create(null);
parent.a = 1;
const child = Object.create(parent);
try {
    console.log("inherited", named.get(child).v);
} catch (err) {
    console.log(err.constructor.name, err.message);
}
child.a = 2;
console.log("shadow", named.get(child).v);

const mixed = db.prepare("select ? as x, :a as y, ? as z");
const row = mixed.get(3, { a: 4 }, 5);
console.log("mixed", row.x, row.y, row.z);
db.close();
