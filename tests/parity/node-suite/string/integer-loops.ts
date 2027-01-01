// Loops that compute integers from the characters of a string: a compiler that
// keeps their numbers as integers must give the same results at every edge.
const show = (name: string, ...values: unknown[]) =>
  console.log(name, ...values.map((v) => (Object.is(v, -0) ? "-0" : typeof v === "string" ? JSON.stringify(v) : String(v))));

// Values whose type the compiler cannot see: with literals alone it picks other
// storage for the numbers.
const dyn = (...values: any[]): any[] => JSON.parse(JSON.stringify([values, 1]))[0];

// FNV-1a in four 16-bit parts, as ETag code computes it.
function fnv(a: any, b: any = a.length) {
  let c = 0, d = 0, e = 8997, f = 0, g = 33826, h = 0, i = 40164, j = 0, k = 52210;
  for (; c < b; )
    (e ^= a.charCodeAt(c++)), (d = 435 * e), (f = 435 * g), (h = 435 * i), (j = 435 * k), (h += e << 8), (j += g << 8), (f += d >>> 16), (e = 65535 & d), (h += f >>> 16), (g = 65535 & f), (k = (j + (h >>> 16)) & 65535), (i = 65535 & h);
  return (15 & k) * 281474976710656 + 4294967296 * i + 65536 * g + (e ^ (k >> 4));
}
const long = "<li class=\"row\">Item</li>".repeat(40);
const rope = (n: number) => { let s = ""; for (let i = 0; i < n; i++) s += "part " + i + ";"; return s; };
const strings: [string, any][] = [
  ["empty", ""], ["one", "a"], ["short", "abcde"], ["six", "abcdef"], ["long", long], ["built", rope(60)],
  ["slice", long.slice(3, 90)], ["latin1", "caf\u00e9 ".repeat(9)], ["two-byte", "\u6f22\u5b57".repeat(9)],
  ["pair", "a\u{1f600}b".repeat(9)], ["lone high", "ascii text " + "\ud83d"], ["lone low", "\ude00" + " ascii text"], ["nul", "\0".repeat(9)],
];
for (const [name, s] of strings) show("fnv " + name, fnv(s));
// Long strings that are not ASCII: runs of ASCII between other characters, a
// built string, and two strings of one byte length after each other.
const page = "<p class=\"r\">\u8fb2\u5834 caf\u00e9 \u{1f600} text</p>\n".repeat(50);
show("fnv page", fnv(page), fnv(page.slice(5, 400)), fnv(rope(40) + "\u6f22"), fnv("\ud83d" + page), fnv(page + "\ud83d"), fnv("\u007f\u0080\u07ff\u0800\uffff".repeat(9)));
for (const s of ["\u00e9bcdefgh", "abcdefg\u00e9", "abc\u00e9defg", "\u6f22abcdef"]) show("fnv same bytes", fnv(s));
for (const start of [0, 1, 3, 9, 60]) show("page start " + start, from(page, start, 200), from(page, start, page.length + 3));

// The bound is past the end, not a whole number, not a number, or negative.
for (const b of [0, 1, 7, 8, 9, 40, 2.5, -1, -0, NaN, "8", "x", null, undefined, true]) show("bound " + String(b), fnv("eight ch", b));
show("array", fnv(["a", "b"].join("") + long));
try { show("no string", fnv([1, 2, 3])); } catch (e) { show("no string", (e as Error).constructor.name); }
let reads = 0;
show("own method", fnv({ charCodeAt(i: number) { reads++; return i * 70000.5; }, length: 5 }), reads);

// The index: from a start that may be negative, a fraction, NaN or past the end.
function from(s: any, start: any, end: any) {
  let x = 1;
  for (let i = start; i < end; i++) x = (x * 31 + s.charCodeAt(i)) & 0xffffff;
  return x;
}
for (const start of [0, 3, -2, 0.5, -0, NaN, 100, "2", 2 ** 31, 2 ** 53]) show("start " + String(start), from(long, start, 12));

// The numbers when the loop starts: fractions, -0, NaN, other types.
function mix(s: any, x: any, y: any) {
  for (let i = 0; i < s.length; i++) { y = 435 * x; x = (x ^ s.charCodeAt(i)) & 65535; }
  return [x, y];
}
for (const x of [0, 5, -0, 0.5, -7, 65535, 65536, 2 ** 40, NaN, Infinity, "12", undefined, null, false]) show("entry " + String(x), ...mix("some ascii text", x, 1));
show("no turn", ...mix("", -0, "kept"));
for (const x of dyn(0, 5, -7, 65535, 65536, 2 ** 40, 0.5, "12", null)) show("read entry " + String(x), ...mix(dyn("some ascii text")[0], x, dyn(1)[0]));
show("literal entry", ...mix("some ascii text", 5, 1));

// Values that leave int32, and values that leave the exact integers.
function wide(s: string) {
  let u = 0, m = 7, w = 0, p = 1, n = 0;
  for (let i = 0; i < s.length; i++) {
    u = (u * 33 + s.charCodeAt(i)) >>> 0;
    m = Math.imul(m ^ s.charCodeAt(i), 16777619);
    w = (u * 1048575 + m) | 0;
    n = ~w >> 3;
  }
  for (let i = 0; i < s.length; i++) p = p * 33 + (s.charCodeAt(i) & 15);
  return [u, m, w, p, n];
}
show("wide", ...wide(long), ...wide(dyn(long)[0]));
function zero(s: string) {
  let z = 0, o = 0;
  for (let i = 0; i < s.length; i++) { z = -1 * (s.charCodeAt(i) & 0); o = (o + i) & 7; }
  return [z, o];
}
// Parts beyond 2^31 at the entry and in the loop, and a product at 2^53.
function parts(s: any, a: any, b: any) {
  let c = a, d = b, x = 0, y = 0;
  for (let i = 0; i < s.length; i++) {
    x = c * 4194304 + s.charCodeAt(i);
    y = d * 137438953472 + (x >>> 7);
    c = (x ^ y) & 65535;
    d = (x >>> 16) & 65535;
  }
  return [c, d, x, y];
}
for (const s of [long, page, "abcdef", "abcde\u00e9"]) for (const [a, b] of dyn([0, 0], [65535, 65535], [2 ** 31, 1], [1, 2 ** 53], [-1, 0.5])) show("parts " + a + " " + b, ...parts(s, a, b));
show("negative zero", ...zero("abc"), ...zero(dyn("abc")[0]), ...zero(dyn("abcdefghi")[0]));

// The string changes in the loop, and the counter is not the tested one.
function replaced(s: string, other: string) {
  let x = 0;
  for (let i = 0; i < 9; i++) { x = (x * 3 + s.charCodeAt(i)) & 0xffff; if (i === 4) s = other; }
  return x;
}
show("replaced", replaced("abcdefghijkl", "\u6f22"), replaced("abcdefghijkl", "zyxwvutsrqpo"));
// One function reads two strings of one byte length, one after the other.
function rebound(s: string, other: string) {
  let x = 0;
  for (let i = 0; i < 9; i++) x = (x * 3 + s.charCodeAt(i)) & 0xffff;
  s = other;
  for (let round = 0; round < 2; round++) for (let i = 5; i < 9; i++) x = (x * 3 + s.charCodeAt(i)) & 0xffff;
  return x;
}
show("rebound", rebound("\u6f22abcdefghij", "abcdefghij\u6f22"), rebound("abcdefghij\u6f22", "a\u00e9\u00e9bcdefgh"), rebound("a\u{1f600}\u{1f601}bcdefgh", "\u6f22\u5b57\u6f22\u5b57abcdef"));
// A number that passes 2^31 between two writes and is small again after them.
function between(s: string) {
  let x = 1, y = 0;
  for (let i = 0; i < s.length; i++) {
    x = 1048576 * (x & 65535) + s.charCodeAt(i);
    y = (y ^ (x / 1 - 1048575 * (y & 255))) & 65535;
    x = (x >>> 3) & 65535;
  }
  return [x, y];
}
function high(s: string) {
  let x = 1, y = 0;
  for (let i = 0; i < s.length; i++) { x = 1048576 * (x & 65535) + s.charCodeAt(i); y = (y * 3 + (x > 4294967296 ? 1 : 2)) & 65535; x = (x >>> 3) & 65535; }
  return [x, y];
}
function higher(s: string) {
  let x = 1, y = 0;
  for (let i = 0; i < s.length; i++) { x = 1048576 * (x & 65535) + s.charCodeAt(i); if (x > 4294967296) y = (y * 3 + 1) & 65535; x = (x >>> 3) & 65535; }
  return [x, y];
}
for (const s of [long, page, "abcdefgh"]) show("between", ...between(s), ...high(s), ...higher(s));
function pairs(s: string) {
  let x = 0;
  for (let i = 0; i < s.length; ) x = (x * 5 + s.charCodeAt(i++) + (s.charCodeAt(i++) | 0)) & 0xffff;
  return x;
}
show("pairs", pairs("abcd"), pairs("abcde"), pairs(long));
function longer(s: string) {
  let x = 0;
  for (let i = 0; i < s.length + 2; i++) x = (x * 5 + (s.charCodeAt(i) | 0)) & 0xffff;
  return x;
}
show("past the end", longer("abcdefgh"));
function two(s: string, t: string) {
  let same = 0, x = 0;
  for (let i = 0; i < s.length; i++) { if (s.charCodeAt(i) === t.charCodeAt(i)) same = (same + 1) & 255; else x = (x + i) & 255; }
  return [same, x];
}
show("two strings", ...two("abcdefgh", "abcxefgh"), ...two("abcdefgh", "abc"), ...two("abcdefgh", "\u00e9bcdefgh"), ...two(page, page.replaceAll("text", "next")), ...two(page, long));
{ const [s, t, u] = dyn("abcdefgh", "abcxefgh", "abc"); show("two read strings", ...two(s, t), ...two(s, u), ...two(t, s)); }

// Integers without a string.
function plain(n: any) {
  let e = 8997, d = 0, f = 0, g = 33826;
  for (let c = 0; c < n; c++) (e ^= c & 255), (d = 435 * e), (f = 435 * g), (f += d >>> 16), (e = 65535 & d), (g = 65535 & f);
  return [d, e, f, g];
}
for (const n of [0, 1, 1000, 10.5, -3, NaN, "12"]) show("plain " + String(n), ...plain(n));

// A replaced method is called. Perry refuses to replace a built-in member
// (TypeError); then the loops must still answer with the original method.
const original = String.prototype.charCodeAt;
const both = (s: any, t: any) => [fnv(s), from(t, 0, 12)].join();
const before = both("abcdefgh", long);
// The same characters plus one, through an own method.
const plusOne = (s: string) => ({ length: s.length, charCodeAt: (i: number) => original.call(s, i) + 1 });
const changed = both(plusOne("abcdefgh"), plusOne(long));
let wanted = changed;
try {
  String.prototype.charCodeAt = function (i: number) { return original.call(this, i) + 1; };
} catch (e) {
  wanted = e instanceof TypeError ? before : "a TypeError";
}
show("replaced method", both("abcdefgh", long) === wanted, changed !== before);
if (wanted === changed) String.prototype.charCodeAt = original;
show("restored method", fnv("abcdefgh"), from(long, 0, 12));
// A String object can have its own method everywhere.
const wrapped: any = new String("abcdefgh");
show("String object", fnv(wrapped));
wrapped.charCodeAt = (i: number) => i;
show("String object, own method", fnv(wrapped));

// Each round appends to the string and reads only what is new.
function growing(rounds: number) {
  let s = "", h = 7, i = 0;
  for (let r = 0; r < rounds; r++) {
    s += "part number " + (r & 7) + ";";
    for (; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) & 0xffffff;
  }
  return [h, i, s.length];
}
show("growing", ...growing(300), ...growing(dyn(300)[0]));
// Only a length, of an array, a string, `arguments` and an object with a getter.
function lengths(x: any) {
  let h = 1;
  for (let i = 0; i < x.length; i++) h = (h * 31 + i) & 0xffff;
  return h;
}
let asked = 0;
show("lengths", lengths([1, 2, 3]), lengths("abcdefgh"), lengths({ get length() { asked++; return 4; } }), asked);
function given(..._: any[]) {
  let h = 1;
  for (let i = 0; i < arguments.length; i++) h = (h * 31 + i) & 0xffff;
  return h;
}
show("arguments", given(), given(1, 2, 3));
// Shifts by the counter and by more than 31, a uint32, and unlike branches.
function shifts(s: string) {
  let a = 1, b = 0, c = 0, d = 0;
  for (let i = 0; i < s.length; i++) {
    a = (a << i) ^ s.charCodeAt(i);
    b = (b + (a >>> 0)) >>> (33 & i);
    c = (a >> 35) - (b & 7);
    if (c < 0 && s.charCodeAt(i) > 100) d = c * 3; else if (!(c === 0)) d = ~c;
  }
  return [a, b, c, d];
}
show("shifts", ...shifts(long), ...shifts("abcdefgh"), ...shifts(dyn(long)[0]));

// Three deep, with a bound that no int32 counter reaches.
function nested(s: any, n: any, h: any) {
  for (let a = 0; a < n; a++) for (let b = 0; b < n; b++) for (let c = 0; c < s.length; c++) h = (h * 31 + s.charCodeAt(c) + b) & 0xffffff;
  return h;
}
{ const [s, n, h, f] = dyn("abcdefgh", 3, 7, 2.5); show("nested", nested(s, n, h), nested(s, f, h), nested(s, n, f), nested(s + "\u00e9", n, h)); }

// Strings on both sides of the length that Perry keeps outside the heap.
for (const text of dyn("", "a", "abcde", "abcdefg", "abcdefgh", "abcdefghi")) show("turns " + text.length, ...mix(text, 5, 1), from(text, 0, text.length), from(text, 1, text.length), ...shifts(text));
// Loops that stay in int32: a sum, a count and two hashes, each past 2^31.
function int32s(s: any, a: any, b: any) {
  let c = a, d = b, n = 0;
  for (let i = 0; i < s.length; i++) c = (c + s.charCodeAt(i) * 65537) | 0;
  for (let i = 0; i < s.length; i++) d = ((d << 5) + d + s.charCodeAt(i)) | 0;
  for (let i = 0; i < s.length; i++) if (s.charCodeAt(i) === 97) n = (n + 1) | 0;
  return [c, d, n];
}
for (const s of dyn(long, page, "abcdef", "abcde\u00e9")) for (const [a, b] of dyn([0, 5381], [2 ** 31, -0], [0.5, null])) show("int32 " + a + " " + b, ...int32s(s, a, b));
// The counter's step is in the read, or a part passes 2^32.
function steps(s: any, a: any) {
  const n = s.length;
  let c = a, d = 7, t = 0, p = 0, q = 0;
  while (p < n) c = (c + s.charCodeAt(p++)) | 0;
  for (; q < s.length; ) { t = d * 1048576 + s.charCodeAt(q++) * 16777216; d = (d + (t >>> 9)) & 65535; }
  return [c, d, t, p, q];
}
for (const s of dyn(long, page, "abcdef", "abcde\u00e9")) for (const a of dyn(0, 2 ** 31, 0.5, "x")) show("steps " + a, ...steps(s, a));

// Reads out of order in strings with characters of one to four bytes and lone
// halves. In the first group the tested counter itself steps back or jumps, so
// the integer copy of the loop makes these reads; it ends when the counter is
// past the string. The loops of the second group take the ordinary lowering,
// but for the two that read each unit twice or not at every turn.
function counters(s: any, last: any) {
  let a = 0, b = 0, c = 0, n = 0;
  for (let i = last; i < s.length; i = (i - 1) & 65535) a = (a * 31 + s.charCodeAt(i)) & 0xffffff;
  for (let i = 0; i < s.length; ) { b = (b * 31 + s.charCodeAt(i)) & 0xffffff; i = (i * 7 + 3) & 1023; n = (n + 1) & 65535; if (n > 200) i = 65535; }
  for (let i = 0; i < s.length; ) { c = (c * 31 + s.charCodeAt(i) * 3 + s.charCodeAt(i)) & 0xffffff; i = i ^ 1; if (i & 1) c = (c + 1) & 0xffffff; else i = i + 2; }
  return [a, b, c, n];
}
function orders(s: any) {
  const n = s.length;
  let a = 0, b = 0, c = 0, d = 0, e = 0;
  for (let i = 0; i < n; i++) a = (a * 31 + (s.charCodeAt(i) ^ (s.charCodeAt(i) >> 3))) & 0xffffff;
  for (let i = 0; i < n; i++) if ((i & 3) === 1 || s.charCodeAt(i) > 127) b = (b * 31 + s.charCodeAt(i)) & 0xffffff;
  for (let i = n - 1; i >= 0; i--) c = (c * 31 + s.charCodeAt(i)) & 0xffffff;
  for (let i = 0; i < n; i++) d = (d * 31 + s.charCodeAt((i * 7) % n)) & 0xffffff;
  for (let i = 0; i < n; i++) e = (e * 31 + s.charCodeAt(n - 1 - i) + s.charCodeAt(i ^ (i & 1))) & 0xffffff;
  return [a, b, c, d, e];
}
const every = "z\u00e9\u07ff\u0800\uffff\u{1f600}\u{1f601}q\u{10ffff}";
for (const s of dyn(page, every, every.repeat(9), "caf\u00e9 ".repeat(9), "\u6f22\u5b57".repeat(9), "\u{1f600}".repeat(9), long)) show("orders", ...counters(s, s.length - 1), ...orders(s));
for (const s of ["\ud83d" + every, every + "\ud83d", every + "\ude00" + every, "\ude00\ud83dabcdef\ud83d"]) show("orders of halves", ...counters(s, s.length - 1), ...orders(s), ...int32s(s, 0, 7));

// The reads of a loop that begins inside the string, in one string and in two.
function inside(s: any, t: any, from: any) {
  let a = 0, b = 0;
  for (let i = from; i < s.length; i++) a = (a * 31 + s.charCodeAt(i) + (s.charCodeAt(i) ^ 5) + (s.charCodeAt(i) >> 3)) & 0xffffff;
  for (let i = from; i < s.length; i++) b = (b * 31 + (t.charCodeAt(i) ^ s.charCodeAt(i)) + t.charCodeAt(i) + s.charCodeAt(i)) & 0xffffff;
  return [a, b];
}
for (const [s, t] of [[every, "\u6f22" + every], [every + "\ud83d", "\u{1f600}" + every], [page, page.slice(1) + "\u00e9"]]) {
  const out: number[] = [];
  for (let from = 0; from <= Math.min(s.length, 20); from++) out.push(...inside(s, t, from));
  out.push(...inside(s, t, s.length - 3));
  show("inside", ...out);
}
