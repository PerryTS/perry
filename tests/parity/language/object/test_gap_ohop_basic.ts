// o.hasOwnProperty(k) on plain objects and class instances: results, order, extra/missing args.
const log = [];
function mk(i) { return { a: i, b: i + 1, [Symbol.for("s")]: 1, 3: "x" }; }
class P { constructor(v) { this.v = v; } get g() { return 1; } m() { return 2; } }
const objs = [mk(1), mk(2)];
const ps = [new P(1), new P(2)];
let n = 0;
for (let i = 0; i < 4; i++) {
  const o = objs[i & 1];
  if (o.hasOwnProperty("a")) n += 1;
  if (o.hasOwnProperty("z")) n += 10;
  if (o.hasOwnProperty(3)) n += 100;
  if (o.hasOwnProperty(Symbol.for("s"))) n += 1000;
  const p = ps[i & 1];
  if (p.hasOwnProperty("v")) n += 10000;
  if (p.hasOwnProperty("g")) n += 100000;
  if (p.hasOwnProperty("m")) n += 1000000;
}
console.log(n);
function src(x) { log.push("o"); return x; }
function key(k) { log.push("k:" + k); return k; }
const keyObj = { toString() { log.push("toString"); return "a"; } };
console.log(src(objs[0]).hasOwnProperty(key("a"), key("extra")));
console.log(objs[1].hasOwnProperty(keyObj));
console.log(objs[0].hasOwnProperty());
const u = { undefined: 1 };
console.log(u.hasOwnProperty());
console.log(log.join(","));
const e = {};
console.log(e.hasOwnProperty("toString"), e.hasOwnProperty("hasOwnProperty"));
