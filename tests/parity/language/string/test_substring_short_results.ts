// substring/slice/substr results of 0..6 units: short (inline) and heap strings
// of the same content must be indistinguishable to every consumer.
function mk(parts: string[]): string {
  return parts.join("");
}
const ascii0 = mk(["abcdef", "ghijkl", "mnop"]);
const wide0 = mk(["héllo wor", "ld \u{1F600}\u{1F601} tail"]);
const lone0 = mk(["a\u{1F600}b"]);

const out: string[] = [];
function line(tag: string, v: unknown) {
  out.push(tag + "=" + JSON.stringify(v));
}
function suiteAny(ascii: any, wide: any, lone: any) {

for (let n = 0; n <= 6; n++) {
  const a = ascii.substring(2, 2 + n);
  const b = ascii.slice(2, 2 + n);
  const c = ascii.substr(2, n);
  const heap = mk(ascii.split("").slice(2, 2 + n));
  line("sub" + n, [a, b, c, heap, a === heap, b === heap, c === heap, a == heap, a.length, a === b]);
  line("cmp" + n, [a < heap, a > heap, a.localeCompare(heap), a.concat("x") === heap + "x", a + "|" + b]);
  const m = new Map<string, number>();
  m.set(heap, 1);
  line("map" + n, [m.get(a), m.has(b), m.get(c)]);
  const s = new Set<string>([a, b, c, heap]);
  line("set" + n, s.size);
  const o: Record<string, number> = {};
  o[a] = 7;
  o[heap] = 8;
  line("obj" + n, [Object.keys(o), o[b], o[c], a in o]);
  line("sw" + n, ((x: string) => { switch (x) { case "cdefg": return 5; case "cd": return 2; default: return -1; } })(a));
  line("idx" + n, [a.indexOf("e"), heap.indexOf(a), ascii.indexOf(a), [a, "z"].indexOf(heap), [a].includes(heap)]);
  line("misc" + n, [a.toUpperCase(), a.split(""), a.charAt(0), a[0], a.charCodeAt(0), a.at(-1), a.padStart(7, "-"), `${a}!`, String(a), a.repeat(2), a.trim()]);
}

// out-of-range / negative / swapped / NaN
line("neg", [ascii.substring(-3, 2), ascii.slice(-3, -1), ascii.substr(-4, 3), ascii.substring(4, 1), ascii.slice(4, 1), ascii.substring(NaN, 3), ascii.slice(2), ascii.substr(1), ascii.slice(100), ascii.slice(0, 0), ascii.substring(3, 3), ascii.substr(2, 0)]);

// non-ASCII receivers
for (let n = 0; n <= 6; n++) {
  const a = wide.substring(1, 1 + n), b = wide.slice(1, 1 + n), c = wide.substr(1, n);
  line("wide" + n, [a, b, c, a.length, a === b, b === c]);
}
const hi = wide.indexOf("\u{1F600}");
line("surr", [wide.substring(hi, hi + 1).charCodeAt(0), wide.slice(hi + 1, hi + 2).charCodeAt(0), wide.substr(hi, 3), wide.slice(hi, hi + 4)]);
line("lone", [lone.slice(1, 2).charCodeAt(0), lone.slice(2, 3).charCodeAt(0), lone.substring(0, 2).length, lone.slice(0, 2) === "a\ud83d", lone.slice(2) === "\ude00b"]);

// short receiver
const sh = mk(["ab", "cd"]);
line("short", [sh.substring(1, 3), sh.slice(1), sh.substr(2, 5), sh.substring(0, 4) === "abcd", sh.slice(1, 3) === mk(["b", "c"])]);

// JSON, concat, template, array of results
const parts: string[] = [];
for (let i = 0; i < ascii.length - 2; i += 3) parts.push(ascii.substring(i, i + 3));
line("parts", [parts, parts.join(""), JSON.stringify({ [parts[0]]: parts[1] }), JSON.parse(JSON.stringify(parts)).every((p: string, i: number) => p === parts[i])]);
let acc = "";
for (let i = 0; i < ascii.length; i++) acc += ascii.substring(i, i + 1);
line("acc", [acc === ascii, acc.length]);
const sorted = ascii.split("").map((_, i) => ascii.slice(i, i + 2)).sort();
line("sorted", sorted);

// a "string" key written then read through a heap string
const reg: any = { __proto__: null };
reg[ascii.slice(0, 5)] = "five";
line("reg", [reg[mk(["abc", "de"])], Object.keys(reg)]);

// called through a variable (generic path) and through Function.prototype
const f = ascii.substring;
line("call", [f.call(ascii, 1, 4), (String.prototype.slice as any).apply(ascii, [2, 5]), (ascii as any)["substr"](3, 2)]);

}
function suiteStr(ascii: string, wide: string, lone: string) {

for (let n = 0; n <= 6; n++) {
  const a = ascii.substring(2, 2 + n);
  const b = ascii.slice(2, 2 + n);
  const c = ascii.substr(2, n);
  const heap = mk(ascii.split("").slice(2, 2 + n));
  line("sub" + n, [a, b, c, heap, a === heap, b === heap, c === heap, a == heap, a.length, a === b]);
  line("cmp" + n, [a < heap, a > heap, a.localeCompare(heap), a.concat("x") === heap + "x", a + "|" + b]);
  const m = new Map<string, number>();
  m.set(heap, 1);
  line("map" + n, [m.get(a), m.has(b), m.get(c)]);
  const s = new Set<string>([a, b, c, heap]);
  line("set" + n, s.size);
  const o: Record<string, number> = {};
  o[a] = 7;
  o[heap] = 8;
  line("obj" + n, [Object.keys(o), o[b], o[c], a in o]);
  line("sw" + n, ((x: string) => { switch (x) { case "cdefg": return 5; case "cd": return 2; default: return -1; } })(a));
  line("idx" + n, [a.indexOf("e"), heap.indexOf(a), ascii.indexOf(a), [a, "z"].indexOf(heap), [a].includes(heap)]);
  line("misc" + n, [a.toUpperCase(), a.split(""), a.charAt(0), a[0], a.charCodeAt(0), a.at(-1), a.padStart(7, "-"), `${a}!`, String(a), a.repeat(2), a.trim()]);
}

// out-of-range / negative / swapped / NaN
line("neg", [ascii.substring(-3, 2), ascii.slice(-3, -1), ascii.substr(-4, 3), ascii.substring(4, 1), ascii.slice(4, 1), ascii.substring(NaN, 3), ascii.slice(2), ascii.substr(1), ascii.slice(100), ascii.slice(0, 0), ascii.substring(3, 3), ascii.substr(2, 0)]);

// non-ASCII receivers
for (let n = 0; n <= 6; n++) {
  const a = wide.substring(1, 1 + n), b = wide.slice(1, 1 + n), c = wide.substr(1, n);
  line("wide" + n, [a, b, c, a.length, a === b, b === c]);
}
const hi = wide.indexOf("\u{1F600}");
line("surr", [wide.substring(hi, hi + 1).charCodeAt(0), wide.slice(hi + 1, hi + 2).charCodeAt(0), wide.substr(hi, 3), wide.slice(hi, hi + 4)]);
line("lone", [lone.slice(1, 2).charCodeAt(0), lone.slice(2, 3).charCodeAt(0), lone.substring(0, 2).length, lone.slice(0, 2) === "a\ud83d", lone.slice(2) === "\ude00b"]);

// short receiver
const sh = mk(["ab", "cd"]);
line("short", [sh.substring(1, 3), sh.slice(1), sh.substr(2, 5), sh.substring(0, 4) === "abcd", sh.slice(1, 3) === mk(["b", "c"])]);

// JSON, concat, template, array of results
const parts: string[] = [];
for (let i = 0; i < ascii.length - 2; i += 3) parts.push(ascii.substring(i, i + 3));
line("parts", [parts, parts.join(""), JSON.stringify({ [parts[0]]: parts[1] }), JSON.parse(JSON.stringify(parts)).every((p: string, i: number) => p === parts[i])]);
let acc = "";
for (let i = 0; i < ascii.length; i++) acc += ascii.substring(i, i + 1);
line("acc", [acc === ascii, acc.length]);
const sorted = ascii.split("").map((_, i) => ascii.slice(i, i + 2)).sort();
line("sorted", sorted);

// a "string" key written then read through a heap string
const reg: any = { __proto__: null };
reg[ascii.slice(0, 5)] = "five";
line("reg", [reg[mk(["abc", "de"])], Object.keys(reg)]);

// called through a variable (generic path) and through Function.prototype
const f = ascii.substring;
line("call", [f.call(ascii, 1, 4), (String.prototype.slice as any).apply(ascii, [2, 5]), (ascii as any)["substr"](3, 2)]);

}
out.push("--- any");
suiteAny(ascii0, wide0, lone0);
out.push("--- str");
suiteStr(ascii0, wide0, lone0);
console.log(out.join("\n"));
