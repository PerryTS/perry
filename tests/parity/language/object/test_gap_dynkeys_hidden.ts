// @ts-nocheck
// Spread and Object.keys of tables born from a non-empty literal and then extended by computed
// keys: symbol, index-like and hidden-name keys must not be cloned as plain string keys.
const K = (process.argv.length > 99 ? "q" : "a,b,c,d,e,f").split(",");
const S = Symbol("s");
const S2 = Symbol("t");
function ln(o) { return Object.keys(o).map((k) => k + "=" + String(o[k])).join(","); }
function syms(o) { return Object.getOwnPropertySymbols(o).map((s) => String(s) + "=" + String(o[s])).join(","); }
function all(o) { return ln(o) + "|" + syms(o) + "|" + Reflect.ownKeys(o).map(String).join(","); }
function litSym(b) { const o = { p: b, q: b + 1 }; o[K[0]] = 1; o[S] = 2; o[K[1]] = 3; o[S2] = 4; const t = { ...o }; return all(o) + "/" + all(t); }
function litIdx(b) { const o = { p: b }; o[K[0]] = 1; o["7"] = 2; o[K[1]] = 3; o["1"] = 4; o["01"] = 5; const t = { ...o }; return all(o) + "/" + all(t) + "/" + Object.keys(t).length; }
function litOnly(b) { const o = { p: b, q: 2 }; for (let j = 0; j < 4; j++) o[K[j]] = j; const t = { ...o }; return all(t) + "/" + Object.keys(o).join(","); }
function symFirst(b) { const o = {}; o[S] = b; for (let j = 0; j < 4; j++) o[K[j]] = j; const t = { ...o }; return all(t); }
function symLast(b) { const o = {}; for (let j = 0; j < 4; j++) o[K[j]] = j; o[S] = b; const t = { ...o, extra: 1 }; return all(t); }
function symDelete(b) { const o = { p: b }; o[K[0]] = 1; o[S] = 2; o[K[1]] = 3; delete o[K[0]]; const t = { ...o }; return all(o) + "/" + all(t); }
function symNonEnum(b) { const o = { p: b }; o[K[0]] = 1; Object.defineProperty(o, S, { value: 5, enumerable: false }); o[K[1]] = 3; const t = { ...o }; return all(o) + "/" + all(t); }
function ctor(b) { const o = { p: b }; o[K[0]] = 1; o.__proto__ = 5; o["constructor"] = 6; const t = { ...o }; return all(t); }
const out = [];
for (let r = 0; r < 3; r++) { const b = 10 * r; out.push(litSym(b), litIdx(b), litOnly(b), symFirst(b), symLast(b), symDelete(b), symNonEnum(b), ctor(b)); }
console.log(out.join("\n"));
