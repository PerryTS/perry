// f.hasOwnProperty(k) on function values of every kind: the realm's Object.prototype method.
function plain() {}
const arrow = () => 1;
const method = ({ m() { return 1; } }).m;
function* gen() { yield 1; }
async function asy() { return 1; }
async function* agen() { yield 1; }
const bound = plain.bind(null);
const boundArrow = arrow.bind(null);
class Q {}
class R { static s = 1; static m() {} }
class S extends R {}
const fs: any[] = [plain, arrow, method, gen, asy, agen, bound, boundArrow, Q, R, S, Math.max, Object.keys, parseInt];
const ks: any[] = ["prototype", "length", "name", "s", "m", "caller", "hasOwnProperty", "call"];
for (const f of fs) {
  const row: string[] = [];
  for (const k of ks) row.push(f.hasOwnProperty(k) ? "1" : "0");
  console.log(row.join(""));
}
// Argument order and ToPropertyKey: the receiver, then the argument, then the key's toString.
const log: string[] = [];
const key = { toString() { log.push("key"); return "prototype"; } };
function recv() { log.push("recv"); return plain; }
function arg() { log.push("arg"); return key; }
console.log(recv().hasOwnProperty(arg()), log.join(","));
// Missing argument, a symbol key, a numeric key.
console.log(plain.hasOwnProperty(), Q.hasOwnProperty(Symbol.iterator), arrow.hasOwnProperty(0));
const sym = Symbol("t");
(plain as any)[sym] = 1;
(plain as any)[7] = 1;
console.log(plain.hasOwnProperty(sym), plain.hasOwnProperty(7), plain.hasOwnProperty("7"));
// A key whose toString throws: the error propagates.
try { Q.hasOwnProperty({ toString() { throw new Error("tk"); } } as any); } catch (e: any) { console.log("err", e.message); }
