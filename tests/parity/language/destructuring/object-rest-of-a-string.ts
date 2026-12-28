// Object rest from a string of any length: the rest object has the characters
// by index, without the ones the pattern names. Short and long strings, text
// made at run time, multi-byte characters, String objects, every pattern form.
import { short, texts } from "./object-rest-of-a-string-helper.ts";

// Half of a surrogate pair is printed as its escape.
const text = (v: any): string => (typeof v === "string" ? JSON.stringify(v) : String(v));
const show = (o: any): string =>
  "{" + Reflect.ownKeys(o).map((k) => String(k) + "=" + text(o[k])).join(" ") + "}" + (Object.getPrototypeOf(o) === Object.prototype);
const line = (name: string, ...parts: any[]) => console.log(name, "|", ...parts.map((p) => (typeof p === "object" && p !== null ? show(p) : text(p))));

const all = ["", "a", "ab", "abc", "abcd", "abcde", "abcdef", "é", "é€", "aé", "😀", "a😀b", "\u0000", "\ud800x", ...texts];
const made = all.map((s) => s.split("").join("")).concat([12345, 1.5, true].map((v) => String(v)), JSON.parse('["ab","é","é€","\\u0000"]'));

function param({ ...r }: any) { return r; }
function paramFirst({ 0: a, ...r }: any) { return [a, r]; }
const arrow = ({ length, ...r }: any) => [length, r];
function paramDefault({ 1: b = "none", ...r }: any = "xyz") { return [b, r]; }
class C { m({ 0: a, length, ...r }: any) { return [a, length, r]; } }
function* gen({ 2: c, ...r }: any) { yield c; yield r; }
async function later({ 0: a, ...r }: any) { await null; return [a, r]; }

for (const s of [...all, ...made]) {
  const name = JSON.stringify(s);
  { const { ...r } = s as any; line(name + " all", r); }
  { const { 0: a, ...r } = s as any; line(name + " first", a, r); }
  { const { length, ...r } = s as any; line(name + " length", length, r); }
  { const { 1: b, 3: d = "dflt", 9: z, ...r } = s as any; line(name + " some", b, d, z, r); }
  { const k = s.length > 1 ? "1" : 0; const { [k]: v, ...r } = s as any; line(name + " computed", v, r); }
  { let a: any, r: any; ({ 0: a, ...r } = s as any); line(name + " assign", a, r); }
  { const o: any = {}; ({ ...o.r } = s as any); line(name + " member", o.r); }
  line(name + " param", param(s)); line(name + " paramFirst", ...paramFirst(s)); line(name + " arrow", ...arrow(s));
  line(name + " paramDefault", ...paramDefault(s)); line(name + " method", ...new C().m(s)); line(name + " gen", ...gen(s));
  { const o = new String(s) as any; o.extra = 1; const { 0: a, ...r } = o; line(name + " object", a, r); }
  { const [{ ...r }] = [s] as any; line(name + " nested", r); }
  { const { p: { 0: a, ...r } } = { p: s } as any; line(name + " nested object", a, r); }
}
for (const { ...r } of ["", "ab", "abcdef"] as any) line("for-of", r);
for (const { 0: a, length, ...r } of new Set(["x", "xy", "xyz"]) as any) line("for-of first", a, length, r);
for (var { 1: v, ...w } of ["pq", "pqrst"] as any) line("for-of var", v, w);
try { throw "abc"; } catch ({ 0: a, ...r }: any) { line("catch", a, r); }
line("default", ...paramDefault());

// The rest object is an ordinary object of its own.
const { ...own } = "abc" as any;
own[1] = "B"; own[7] = "new"; own.name = "n"; delete own[0];
line("changed", own); console.log(JSON.stringify(own), Object.keys(own).length, own[2], own[0], own.length, "2" in own);
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(own, "2")));
const { ...shortCopy } = short as any; let joined = "";
for (let i = 0; i < 4; i++) joined += shortCopy[i];
console.log(joined, shortCopy[0] + shortCopy[3], typeof shortCopy[9]);

// Other primitives have nothing to copy.
for (const p of [5, -0.5, true, false, 10n, Symbol("s")] as any[]) { const { toString, ...r } = p; line(typeof p, typeof toString, r); }
for (const p of [null, undefined] as any[]) { try { const { ...r } = p; line("copied", r); } catch (e) { console.log(String(p), (e as Error).name); } }
let total = 0;
for (let i = 0; i < 20000; i++) { const { 0: a, ...r } = (i % 2 ? "abc" : "abcdefgh") as any; total += (a + r[1] + r[2]).length; }
console.log(total);
later("wxyz").then((x) => line("async", ...x));
