// @ts-nocheck
// MAPMIXED: Proxy, WeakMap, function objects, arrays and `new F` instances beside a Map.
const m = new Map();
const px = new Proxy(new Map(), {
  get(t, k, r) { if (k === "get") return (key) => "px:" + key; if (k === "set") return () => "px-set"; return Reflect.get(t, k); },
});
const wm = new WeakMap();
const wk = {};
function fnObj() {}
fnObj.get = (k) => "fn:" + k;
fnObj.set = () => "fn-set";
const arr = [1, 2];
arr.get = (k) => "arr:" + k;
arr.set = () => "arr-set";
function F() { this.v = 3; }
F.prototype.get = function (k) { return "F:" + this.v; };
F.prototype.set = function () { return "F-set"; };
// one array literal per call: a shared array would merge every kind into every site
function a(rs) { const o = []; for (let i = 0; i < 4; i++) { const r = rs[i % rs.length]; o.push(String(r.set(r === wm ? wk : "k", i)), String(r.get(r === wm ? wk : "k"))); } return o.join(","); }
function b(rs) { const o = []; for (let i = 0; i < 6; i++) { const r = rs[i % rs.length]; o.push(String(r.set(r === wm ? wk : "k", i)), String(r.get(r === wm ? wk : "k"))); } return o.join(","); }
function c(rs) { const o = []; for (let i = 0; i < 4; i++) { const r = rs[i % rs.length]; o.push(String(r.set("k", i)), String(r.get("k"))); } return o.join(","); }
function d(rs) { const o = []; for (let i = 0; i < 4; i++) { const r = rs[i % rs.length]; o.push(String(r.set("k", i)), String(r.get("k"))); } return o.join(","); }
function e(rs) { const o = []; for (let i = 0; i < 4; i++) { const r = rs[i % rs.length]; o.push(String(r.set("k", i)), String(r.get("k"))); } return o.join(","); }
console.log(a([px, m]));
console.log(b([wm, m, { get() { return "o"; }, set() { return "o-set"; } }]));
console.log(c([fnObj, m]));
console.log(d([arr, m]));
console.log(e([new F(), m]));
console.log(m.get("k"), m.size);
