// Every producer of a string of 0..6 units: short (inline) and heap strings of
// the same content must be indistinguishable to ===, !==, Map, Set, switch,
// object keys and every method, whichever producer made them.
function mk(parts: string[]): string {
  return parts.join("");
}
const out: string[] = [];
function line(tag: string, v: unknown) {
  out.push(tag + "=" + JSON.stringify(v));
}
function eqRow(xs: unknown[]): string {
  let s = "";
  for (let i = 0; i < xs.length; i++) {
    for (let j = 0; j < xs.length; j++) {
      s += xs[i] === xs[j] ? "1" : (xs[i] !== xs[j] ? "0" : "?");
    }
    s += "|";
  }
  return s;
}

const src = mk(["abcdef", "ghijkl"]);
const lits = ["", "a", "ab", "abc", "abcd", "abcde", "abcdef"];

function producers(n: number): string[] {
  const codes: number[] = [];
  for (let i = 0; i < n; i++) codes.push(97 + i);
  const p: string[] = [];
  p.push(src.substring(0, n));
  p.push(src.slice(0, n));
  p.push(String.fromCharCode(...codes));
  p.push(codes.map((c) => String.fromCodePoint(c)).join(""));
  p.push(src.split("").slice(0, n).join(""));
  p.push(mk(src.slice(0, n).split("")));
  p.push(src.toUpperCase().substring(0, n).toLowerCase());
  p.push(("  " + src.substring(0, n) + "  ").trim());
  p.push(src.substring(0, n).padStart(n, "z"));
  p.push(n === 0 ? "" : "a".repeat(1) + src.substring(1, n));
  p.push(`${src.substring(0, n)}`);
  p.push(String(src.substring(0, n)));
  p.push(src.substring(0, n).normalize());
  p.push(n === 0 ? "" : src.charAt(0) + src.substring(1, n));
  p.push(JSON.parse(JSON.stringify(src.substring(0, n))));
  p.push(src.replace(src, src.substring(0, n)));
  p.push(src.substring(0, n).split(",")[0]);
  p.push(Object.keys({ [src.substring(0, n)]: 1 })[0]);
  const m = /^(.*)$/.exec(src.substring(0, n));
  p.push(m ? m[1] : "?");
  p.push(src.substring(0, n).concat(""));
  p.push([src.substring(0, n)].join());
  return p;
}

for (let n = 0; n <= 6; n++) {
  const p = producers(n);
  const lit = lits[n];
  line("eq" + n, eqRow(p));
  line("lit" + n, p.map((x) => (x === lit ? 1 : 0) + (x !== lit ? 2 : 0)).join(""));
  line("litany" + n, p.map((x) => { const a: any = x; const b: any = lit; return a === b ? 1 : 0; }).join(""));
  const map = new Map<string, number>();
  map.set(lit, 1);
  line("map" + n, p.map((x) => map.get(x) ?? 0).join(""));
  const set = new Set<string>(p);
  set.add(lit);
  line("set" + n, set.size);
  const o: Record<string, number> = {};
  for (const x of p) o[x] = (o[x] ?? 0) + 1;
  line("obj" + n, [Object.keys(o).length, o[lit]]);
  line("sw" + n, p.map((x) => { switch (x) { case "": return 0; case "a": return 1; case "ab": return 2; case "abc": return 3; case "abcd": return 4; case "abcde": return 5; case "abcdef": return 6; default: return 9; } }).join(""));
  line("len" + n, p.map((x) => x.length).join(""));
  line("misc" + n, [p[2] + p[3], p[2] < p[4], p[5].localeCompare(lit), p.indexOf(lit), p.includes(lit), lits.indexOf(p[6])]);
}

// literal compares through a parameter (Json readChar shape)
class Reader {
  current: string | null = null;
  input: string;
  index = 0;
  constructor(s: string) { this.input = s; }
  read() { this.current = this.index < this.input.length ? this.input.substring(this.index, this.index + 1) : null; this.index++; }
  readChar(ch: string): boolean { if (this.current !== ch) return false; this.read(); return true; }
}
const r = new Reader(mk(["{", "\"a\"", ":", "1", "}"]));
r.read();
line("reader", [r.readChar("{"), r.readChar("["), r.readChar("\""), r.readChar("a"), r.readChar("\""), r.readChar(":"), r.readChar("1"), r.readChar("}"), r.readChar("}"), r.current]);

// non-ASCII and lone surrogates of at most five bytes: either form, same answers
const wide = mk(["é", "ü"]);
const wides = [wide, "éü", String.fromCharCode(0xe9, 0xfc), wide.substring(0, 2), wide.slice(0), `${wide}`, wide.toLowerCase()];
line("wide", eqRow(wides));
const lone = String.fromCharCode(0xd83d);
const lones = [lone, "\ud83d", mk(["\ud83d"]), lone.substring(0, 1), (lone + "x").slice(0, 1), String.fromCharCode(0xd83d, 0x61).charAt(0)];
line("lone", eqRow(lones));
line("lonemap", [new Set(lones).size, new Map([[lone, 1]]).get("\ud83d")]);
const mixed = [lone + "a", "\ud83da", mk(["\ud83d", "a"]), String.fromCharCode(0xd83d, 0x61)];
line("lonemix", eqRow(mixed));

// numbers to strings
const nums = [0, 7, 42, -1, 1.5, 12345, 123456, NaN];
line("num", nums.map((x) => { const s = String(x); const t = x.toString(); const u = `${x}`; const v = "" + x; return [s === t, t === u, u === v, s === x.toFixed(x % 1 === 0 || x !== x ? 0 : 1)]; }));
line("radix", [(255).toString(16) === "ff", (5).toString(2) === "101", (1).toFixed(2) === "1.00", (0.5).toPrecision(1) === "0.5"]);



// proven-string operands: inline vs heap of every length
function seq(a: string, b: string): boolean { return a === b; }
function sne(a: string, b: string): boolean { return a !== b; }
const heaps = [mk(["ab", "c"]), mk(["abcde", "f"]), mk(["é"]), mk(["abc", "defgh"]), mk([])];
const smalls = ["abc", "abcde", "é", "", src.substring(0, 3), src.substring(0, 0)];
const rows: string[] = [];
for (const h of heaps) rows.push(smalls.map((s) => (seq(s, h) ? "1" : "0") + (seq(h, s) ? "1" : "0") + (sne(s, h) ? "1" : "0")).join(","));
line("typed", rows);
for (const l of out) console.log(l);
