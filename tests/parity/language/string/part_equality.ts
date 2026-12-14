// `s.slice(a, b) === t`, `s.substring(a, b) === t`, `s.substr(a, n) === t` and
// `s[i] === "c"` answer what building the part and comparing it answers.

declare const process: any;
const opaque = (v: any): any => (process.argv.length > 1000 ? null : v);

const texts: string[] = [
  "", "a", "ab", "abc.d", "source.ts", "string.quoted.double.ts",
  "punctuation.definition.string.begin.ts", "a\0b", "\0", "é", "aéb", "日本語テスト", "x日",
  "\u{1F600}", "a\u{1F600}b", "\uD83D", "\uDE00", "a\uD83Db", "\uDE00\uD83D",
  "ÿþ latin one é", "0123456789abcdefghijklmnopqrstuvwxyz",
];
const built = texts.map((t) => opaque(t.split("").join("")) as string);
const indices: any[] = [
  undefined, NaN, -0, 0, 1, 2, 3, 1.5, 0.9, -0.5, -1, -2, -100, 5, 6, 7, 100,
  2147483647, 2147483648, 4294967296, -2147483648, -4294967297, 1e300, -1e300, Infinity, -Infinity,
  null, true, "2", "x", 2n === 2n ? "0x1" : 0,
];

const slice2 = (s: string, a: number, b: number, t: string): boolean => s.slice(a, b) === t;
const substring2 = (s: string, a: number, b: number, t: string): boolean => s.substring(a, b) === t;
const substr2 = (s: string, a: number, b: number, t: string): boolean => s.substr(a, b) === t;
const slice2r = (s: string, a: number, b: number, t: string): boolean => t !== s.slice(a, b);
const substring2r = (s: string, a: number, b: number, t: string): boolean => t !== s.substring(a, b);
const substr2r = (s: string, a: number, b: number, t: string): boolean => t !== s.substr(a, b);
const slice1 = (s: string, a: number, t: string): boolean => s.slice(a) === t;
const substring1 = (s: string, a: number, t: string): boolean => s.substring(a) === t;
const substr1 = (s: string, a: number, t: string): boolean => s.substr(a) === t;
const slice0 = (s: string, t: string): boolean => s.slice() === t;
const substring0 = (s: string, t: string): boolean => s.substring() === t;

// The expected part, built by concatenating code units: none of the routes
// under test.
function part(s: string, start: number, end: number): string {
  let out = "";
  for (let i = start; i < end; i++) out += String.fromCharCode(s.charCodeAt(i));
  return out;
}
const toInt = (v: any): number => {
  const n = Number(v);
  return n !== n ? 0 : Math.trunc(n);
};
const rel = (len: number, i: number): number => (i < 0 ? Math.max(len + i, 0) : Math.min(i, len));

let checked = 0;
let wrong = 0;
let digest = 0;
function expect(label: string, got: boolean, want: boolean): void {
  checked++;
  digest = (digest * 31 + (got ? 1 : 2)) % 1000003;
  if (got !== want) {
    wrong++;
    if (wrong < 20) console.log("WRONG", label, got, want);
  }
}

for (const s of built) {
  const len = s.length;
  for (const a of indices) {
    const ia = toInt(a);
    for (const b of indices) {
      const eSlice = part(s, rel(len, ia), b === undefined ? len : rel(len, toInt(b)));
      const lo = Math.min(Math.max(ia, 0), len);
      const hi = b === undefined ? len : Math.min(Math.max(toInt(b), 0), len);
      const eSubstring = part(s, Math.min(lo, hi), Math.max(lo, hi));
      const from = rel(len, ia);
      const count = b === undefined ? len - from : Math.min(Math.max(toInt(b), 0), len - from);
      const eSubstr = part(s, from, from + count);
      for (const t of [eSlice, eSubstring, eSubstr, "", s, "ab", "a"]) {
        const l = JSON.stringify([s, String(a), String(b), t]);
        expect("slice " + l, slice2(s, a, b, t), same(eSlice, t));
        expect("substring " + l, substring2(s, a, b, t), same(eSubstring, t));
        expect("substr " + l, substr2(s, a, b, t), same(eSubstr, t));
        expect("slice r " + l, slice2r(s, a, b, t), !same(eSlice, t));
        expect("substring r " + l, substring2r(s, a, b, t), !same(eSubstring, t));
        expect("substr r " + l, substr2r(s, a, b, t), !same(eSubstr, t));
      }
    }
    for (const t of [part(s, rel(len, ia), len), part(s, Math.min(Math.max(ia, 0), len), len), s, ""]) {
      expect("slice1", slice1(s, a, t), same(part(s, rel(len, ia), len), t));
      expect("substring1", substring1(s, a, t), same(part(s, Math.min(Math.max(ia, 0), len), len), t));
      expect("substr1", substr1(s, a, t), same(part(s, rel(len, ia), len), t));
    }
  }
  expect("slice0", slice0(s, s), true);
  expect("substring0", substring0(s, s + "x"), false);
}
function same(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a.charCodeAt(i) !== b.charCodeAt(i)) return false;
  return true;
}
console.log("ranges", checked, wrong, digest);

// One-unit index compares, with the literal on either side.
const dot = (s: string, i: any): boolean => s[i] === ".";
const notDot = (s: string, i: any): boolean => "." !== s[i];
const nul = (s: string, i: any): boolean => s[i] === "\0";
const eAcute = (s: string, i: any): boolean => s[i] === "é";
const row: string[] = [];
for (const s of [...built, ".", "..", "....", "......."]) {
  for (const i of [...indices, "length", "1.5", "-1", "01", {}, Symbol.iterator]) {
    row.push(dot(s, i) ? "1" : "0", notDot(s, i) ? "1" : "0", nul(s, i) ? "1" : "0", eAcute(s, i) ? "1" : "0");
  }
}
console.log("index", row.length, row.join(""));

// Values that are not the string the annotation says.
const attempt = (f: () => unknown): string => {
  try {
    return String(f());
  } catch (e) {
    return (e as Error).name;
  }
};
const lies: any[] = [undefined, null, 5, true, 7n, {}, [".", "b"], new String("ab.c"), Symbol("s"), { slice: () => "ab", substr: () => "ab", substring: () => "ab", 0: "." }];
for (const v of lies) {
  console.log(
    typeof v,
    attempt(() => slice2(v, 0, 2, "ab")), attempt(() => substring2(v, 0, 2, "ab")), attempt(() => substr2(v, 0, 2, "ab")),
    attempt(() => dot(v, 0)), attempt(() => dot(v, 2)), attempt(() => notDot(v, 0)),
    attempt(() => slice2("ab", 0, 2, v)), attempt(() => substr2("", 0, 2, v)), attempt(() => substring2r("ab", 0, 2, v)),
  );
}
console.log(slice2("undefined", 0, 9, opaque(undefined)), slice2("5", 0, 1, opaque(5)), substr2("null", 0, 4, opaque(null)));

// Order of evaluation, and coercions that run user code.
const log: string[] = [];
const say = <T,>(name: string, v: T): T => (log.push(name), v);
const index = (name: string, n: number): any => ({ valueOf: () => say(name, n) });
console.log(say("s", "abc").slice(say("a", 0), say("b", 2)) === say("t", "ab"), log.splice(0).join());
console.log(say("t", "ab") === say("s", "abc").substr(say("a", 0), say("b", 2)), log.splice(0).join());
console.log(slice2("abc", index("a", 1), index("b", 3), "bc"), substring2("abc", index("a", 3), index("b", 1), "bc"), substr2r("abc", index("a", 1), index("b", 1), "b"), log.splice(0).join());
console.log(say("s", "a.c")[say("i", 1)] === ".", log.splice(0).join());
function rebinds(s: string, t: string): string {
  const before = s.slice(0, (t = "ab").length) === t;
  const after = t === s.slice(0, (t = "zz").length);
  return `${before} ${after} ${t}`;
}
console.log(rebinds("abc", "q"), rebinds("zz", "ab"));
function captured(s: any): boolean {
  let t = "no";
  const o: string = s ?? ({ slice: () => ((t = "yes"), "yes") } as any);
  return o.slice(0, 3) === t;
}
console.log(captured(opaque(undefined)), captured("no"), captured("yes"));
console.log(attempt(() => slice2("abc", Symbol("i") as any, 1, "a")), attempt(() => substr2("abc", 1n as any, 1, "b")));

// A collection between the operands.
const churn = (n: number): number => {
  let keep: string[] = [];
  for (let i = 0; i < 20000; i++) keep.push("x" + i);
  return n + (keep.length - 20000);
};
let moved = 0;
for (let i = 0; i < 20; i++) {
  const s = "source." + i;
  const t = "source" + (i < 0 ? "x" : "");
  if (s.slice(0, churn(6)) === t) moved++;
  if (t === s.substr(0, churn(6))) moved++;
  if (s[churn(6)] === ".") moved++;
}
console.log("moved", moved);
