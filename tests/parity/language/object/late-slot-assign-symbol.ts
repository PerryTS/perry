// R-LATE-SLOTS: a Symbol key is no late key. `Object.assign` copies the
// source's String keys before its Symbol keys, so the String key arrives
// while the Symbol's place before it is still empty.
const s = Symbol("v");
const src: any = { a: 1 };
src[s] = 2;
const src2: any = { a: 3 };
Object.defineProperty(src2, s, { value: 4, enumerable: true });
function one() { const o: any = Object.assign({}, src); return [o.a, o[s]]; }
function two() { const o: any = Object.assign({}, src2); o.b = 5; return [o.a, o[s], o.b]; }
function three() { const o: any = {}; o[s] = 6; o.a = 7; return [o.a, o[s], Object.keys(o).join(",")]; }
function four() { const o: any = {}; o.a = 8; o[Symbol.iterator] = 9; o.c = 10; return [o.a, o[Symbol.iterator], o.c]; }
console.log(one().join("|"), two().join("|"), three().join("|"), four().join("|"));
