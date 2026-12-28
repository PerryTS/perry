// Object.assign from a string and `{ ...string }` copy its UTF-16 code units:
// a character outside the BMP gives two keys, half of a pair is copied as it is.
const text = (v: any): string => (typeof v === "string" ? JSON.stringify(v) : String(v));
const show = (o: any): string => (o === null || typeof o !== "object" ? text(o) : (Array.isArray(o) ? "array" + o.length : "") + "{" + Reflect.ownKeys(o).map((k) => String(k) + "=" + text(o[k as any])).join(" ") + "}");
const desc = (o: any): string => Reflect.ownKeys(o).map((k) => { const d: any = Object.getOwnPropertyDescriptor(o, k); return String(k) + ("value" in d ? ":" + text(d.value) : ":accessor") + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : ""); }).join(" ");
const line = (name: string, f: () => any) => { let r; try { r = show(f()); } catch (e) { r = (e as Error).name; } console.log(name, "|", r); };

const texts = ["", "a", "abc", "abcdefgh", "é", "aéz", "€", "\u0000", "😀", "a😀", "😀😀b", "\ud83d", "\ude00", "x\udc00y", "\ude00\ud83d", "abc\ud800def", "a longer text with 😀 in it"];
class Point { x = 1; }
const forms: Record<string, (s: any) => any> = {
  assign: (s) => Object.assign({}, s), assignNames: (s) => Object.assign({ z: 1, a: 2 }, s), assignIndex: (s) => Object.assign({ 1: "one", 40: "far", z: 1 }, s),
  assignVariable: (s) => { const t: any = {}; const r = Object.assign(t, s); return r === t ? t : "other"; }, assignTwo: (s) => Object.assign({}, s, "Z"), assignLonger: (s) => Object.assign({}, "yz", s), assignMixed: (s) => Object.assign({}, { a: 1, 0: "n" }, s, null, 5, ["A"], { 1: "o" }),
  assignArray: (s) => Object.assign([], s), assignFull: (s) => Object.assign([1, 2, 3], s), assignClass: (s) => Object.assign(new Point(), s), assignNull: (s) => Object.assign(Object.create(null), s), assignInherit: (s) => Object.assign(Object.create({ 0: "p", q: 1 }), s),
  spread: (s) => ({ ...s }), spreadAfter: (s) => ({ z: 1, ...s }), spreadAfterIndex: (s) => ({ 0: "n", 7: "m", ...s }), spreadBefore: (s) => ({ ...s, z: 1 }), spreadBeforeIndex: (s) => ({ ...s, 0: "n", 50: "f" }), spreadBetween: (s) => ({ a: 1, ...s, z: 2 }),
  spreadTwo: (s) => ({ ...s, ...("ZY" as any) }), spreadObject: (s) => ({ ...{ a: 1 }, ...s, ...{ 1: "o" } }), spreadComputed: (s) => ({ ["k" + 1]: 1, ...s, ["1"]: "c" }), spreadGetter: (s) => ({ get g() { return 1; }, ...s }), spreadOfSpread: (s) => ({ ...{ ...s } }), assignOfSpread: (s) => Object.assign({}, { ...s }),
  wrapped: (s) => Object.assign({}, Object(s)), wrappedSpread: (s) => ({ ...Object(s) }),
};
for (const s of texts) for (const [n, f] of Object.entries(forms)) {
  line(JSON.stringify(s) + " " + n, () => f(s));
  line(JSON.stringify(s) + " " + n + " made", () => f(s.split("").join("")));
}
for (const s of ["ab", "a😀", "\ud83dx"]) { console.log(desc(Object.assign({ z: 1 }, s))); console.log(desc({ z: 1, ...(s as any) })); console.log(desc(Object.assign([], s))); }

// Code of the program sees every store of Object.assign, and none of a spread.
const log: string[] = [];
const seen = (name: string, f: () => any) => { log.length = 0; let r; try { r = show(f()); } catch (e) { r = (e as Error).name; } console.log(name, "|", log.join(" "), "|", r); };
const setter = (at: any) => ({ get [at]() { return "got"; }, set [at](v: any) { log.push(at + "=" + text(v)); } });
for (const s of ["abc", "a😀b", "\ud83d\ud83d"] as any[]) {
  seen("setter", () => Object.assign(setter(1), s));
  seen("setter that adds", () => { const t: any = { set 0(v: any) { log.push(text(v)); t[1] = "early"; t.n = 1; } }; return Object.assign(t, s); });
  seen("setter that freezes", () => { const t: any = { set 0(v: any) { log.push(text(v)); Object.freeze(t); } }; return Object.assign(t, s); });
  seen("inherited setter", () => Object.assign(Object.create(setter(2)), s));
  seen("inherited read-only", () => Object.assign(Object.create(Object.freeze({ 1: "fixed" })), s));
  seen("read-only", () => { const t = Object.defineProperty({}, "1", { value: "fixed", enumerable: true }); try { return Object.assign(t, s); } finally { log.push(show(t)); } });
  seen("frozen", () => Object.assign(Object.freeze({}), s));
  seen("not extensible", () => { const t = Object.preventExtensions({ 0: "n" }); try { return Object.assign(t, s); } finally { log.push(show(t)); } });
  seen("sealed", () => Object.assign(Object.seal({ 0: "n", 1: "m", 2: "l", 3: "k" }), s));
  seen("proxy", () => Object.assign(new Proxy({} as any, { set(t, k, v) { log.push(String(k) + "=" + text(v)); t[k] = v; return true; }, defineProperty(t, k, d) { log.push("define"); return Reflect.defineProperty(t, k, d); } }), s));
  seen("proxy that refuses", () => Object.assign(new Proxy({} as any, { set: () => false }), s));
  seen("string object", () => Object.assign(Object("x"), s));
  seen("typed array", () => Object.assign(new Uint8Array(2), s === "abc" ? "12" : s));
  seen("function", () => { const f: any = () => 0; Object.assign(f, s); return { 0: f[0], 1: f[1], keys: Object.keys(f).join() }; });
  seen("map", () => { const m: any = Object.assign(new Map(), s); return { 0: m[0], 1: m[1], size: m.size }; });
  seen("proxy in a spread", () => ({ ...new Proxy(Object(s), { ownKeys(t) { log.push("keys"); return Reflect.ownKeys(t); }, get(t, k) { log.push("get " + String(k)); return (t as any)[k]; } }) }));
}

// The copy is an ordinary object afterwards.
for (const make of [(s: any) => Object.assign({}, s), (s: any) => ({ ...s }), (s: any) => ({ k: 0, ...s })] as any[]) for (const s of ["abcd", "a😀d"]) {
  let o = make(s); o[4] = "e"; o.n = 1; o[1] = "B"; delete o[2]; o[2000] = "far"; line("changed", () => o);
  o = make(s); delete o[0]; o[0] = "again"; line("deleted", () => ({ ...o })); line("rest", () => { const { 1: a, ...r } = make(s); return r; });
  line("frozen after", () => { const f = Object.freeze(make(s)); try { f[0] = "x"; } catch { } return f; });
  line("text", () => JSON.stringify(make(s)) + Object.values(make(s)).join("") + Object.entries(make(s)).join(";") + (0 in make(s)) + (9 in make(s)));
  line("fill", () => { const r = make(s); for (let i = 0; i < 3000; i++) r[i] = i; return Object.keys(r).length + " " + r[2999]; });
}
let long = ""; for (let i = 0; i < 3000; i++) long += String.fromCharCode(i % 7 === 0 ? 0xd800 + (i % 2048) : 32 + (i % 500));
let same = 0; const kept: any[] = [];
for (let n = 0; n < 40; n++) { const t = long.slice(n * 7, 2000 + n * 20); kept.push([t, Object.assign({}, t), { ...(t as any) }, Object.assign([], t)]); }
for (const [t, ...copies] of kept) for (const c of copies) { let ok = Object.keys(c).length === t.length; for (let i = 0; i < t.length; i++) if (c[i] !== t[i]) ok = false; if (ok) same++; }
console.log("long", same);

// A source that `+=` built, copied and then appended to again.
const appendedTo = (part: string, count: number): string => { let s = part.repeat(60); for (let i = 0; i < count; i++) s += part + i; return s; };
const sumOf = (o: any): string => { const keys = Object.keys(o); let h = 0; for (const k of keys) h = (h * 31 + String(o[k]).charCodeAt(0) + k.length) % 1000003; return keys.length + " " + h + " " + text(o[keys.length - 1]); };
const copiesOf: Record<string, (s: any) => any> = {
  assign: (s) => Object.assign({}, s), assignNames: (s) => Object.assign({ z: 1 }, s), assignArray: (s) => Object.assign([], s), spread: (s) => ({ ...s }), spreadAfter: (s) => ({ z: 1, ...s }),
  rest: (s) => { const { ...r } = s; return r; }, restWithout: (s) => { const { 1: a, length: n, ...r } = s; return r; },
};
for (const [n, f] of Object.entries(copiesOf)) {
  for (const part of ["abcdefgh", "aé€ü z", "x😀y", "\ud83d"]) for (const count of [1, 4, 9]) {
    let s = appendedTo(part, count);
    const before = f(s), first = sumOf(before), length = s.length;
    s += "after"; s += "\ude00"; s += part;
    console.log(n, text(part), count, first, sumOf(before) === first, before[length], sumOf(f(s)), sumOf(f(s.slice(length))));
  }
  // The halves of a pair arrive in two appends, and a copy is taken between them.
  let pair = appendedTo("abcdefgh", 6); pair += "\ud83d"; const half = f(pair), end = pair.length - 1; pair += "\ude00"; const whole = f(pair); pair += "!";
  console.log(n, "pair", text(half[end]), half[end + 1], text(whole[end]), text(whole[end + 1]), whole[end + 2], text(f(pair)[end + 2]), sumOf(half), sumOf(whole), sumOf(f(pair)));
}
let grown = ""; const partly: any[] = [];
for (let i = 0; i < 400; i++) { grown += i % 9 ? "text " + i : "é😀"; if (i % 40 === 39) partly.push([grown.length, Object.assign({}, grown), { ...(grown as any) }]); }
console.log("grown", partly.map(([n, a, b]) => sumOf(a) + (sumOf(a) === sumOf(b)) + (a[n] === undefined) + (a[n - 1] === grown[n - 1])).join(" "));
