// @ts-nocheck
// MAPRW: receiver once, before the arguments; nullish receiver throws before the arguments run.
const log = [];
const m = new Map();
function recv() { log.push("recv"); return m; }
function key(k) { log.push("key:" + k); return k; }
function val(v) { log.push("val:" + v); return v; }
recv().set(key("a"), val(1));
console.log(recv().get(key("a")), log.join(","));
const pool = [m, new Map()];
pool[1].set("b", 2);
for (let i = 0; i < 4; i++) { pool[i & 1].set("i" + i, i); }
console.log(pool[0].get("i2"), pool[1].get("i3"), pool[1].get("b"));
let maybe = null;
log.length = 0;
try { maybe.get(key("x")); } catch (e) { console.log(e.constructor.name, log.length); }
maybe = undefined;
try { maybe.set(key("y"), val(2)); } catch (e) { console.log(e.constructor.name, log.length); }
function late() { return tdz.get("x"); }
try { late(); } catch (e) { console.log(e.constructor.name); }
const tdz = new Map([["x", 42]]);
console.log(late());
