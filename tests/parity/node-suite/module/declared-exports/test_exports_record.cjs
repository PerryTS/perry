// A CommonJS module's `exports` object is born from its
// declared-keys family alone (no class birth, no prototype row). Its
// observable behaviour must stay Node's.
const a = require("./fixtures/exp-a.cjs");
console.log("proto is Object.prototype", Object.getPrototypeOf(a) === Object.prototype);
console.log("keys", JSON.stringify(Object.keys(a)));
console.log("values", a.x, a.y, typeof a.f, a.f(2));
console.log("hasOwnProperty", a.hasOwnProperty("x"), "toString" in a, a.toString());
a.late = 7;
console.log("late key", JSON.stringify(Object.keys(a)), a.late);
delete a.y;
console.log("after delete", JSON.stringify(Object.keys(a)), a.y, "y" in a);
a.y = "again";
console.log("re-added", JSON.stringify(Object.keys(a)), a.y);
console.log("descriptor", JSON.stringify(Object.getOwnPropertyDescriptor(a, "x")));
console.log("instanceof Object", a instanceof Object, a.constructor === Object);
console.log("own late in module", a.readLate());

const f = require("./fixtures/exp-fn.cjs");
console.log("module.exports = f", typeof f, f(3), f.extra, Object.getPrototypeOf(f) === Function.prototype);

const c1 = require("./fixtures/cyc-1.cjs");
const c2 = require("./fixtures/cyc-2.cjs");
console.log("cycle", c1.name, c1.sawTwo, c2.name, c2.sawOneName, c2.sawOneDone, c1.done);

const cache = require.cache;
console.log("require.cache proto null", Object.getPrototypeOf(cache) === null);
const key = require.resolve("./fixtures/exp-a.cjs");
console.log("cached exports", cache[key].exports === a, key in cache);
console.log("cache toString", typeof cache.toString, "hasOwnProperty" in cache);

const g = require("./fixtures/exp-a.cjs");
console.log("same object", g === a, g.late);
