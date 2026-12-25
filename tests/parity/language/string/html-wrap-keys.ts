// CreateHTML (ECMA-262 B.2.2.2.1), normalize (22.1.3.15) and TrimString
// (22.1.3.32.1) of constants, known prefixes and converted receivers, used
// as the keys of an ordinary dictionary.
const some = (n: number): boolean => process.argv.length > n;
const d: any = {
  "<sub>abc</sub>": 1,
  "<sub>q</sub>": 2,
  "<sub>5</sub>": 3,
  "<sub><sub>x</sub></sub>": 4,
  own: 5,
  "a\u226f": 6,
  "ab": 7,
  "<a name=\"v&quot;&w\">x\"</a>": 8,
  "<a href=\"undefined\">x</a>": 9,
  "<font color=\"7\">x</font>": 10,
};
const node: any = { sub() { return "own"; }, normalize() { return this; } };
const recv = (i: number): any => [node, "abc", "q"][i];
for (let i = 0; i < 3; i++) {
  const k = recv(i).sub("w").normalize();
  console.log(k, d[k], d[k] === undefined);
}
const s: any = "x";
console.log(s.big(), s.blink(), s.bold(), s.fixed(), s.italics());
console.log(s.small(), s.strike(), s.sub(), s.sup());
console.log(s.anchor('a"b'), s.fontcolor("red"), s.fontsize(7), s.link("u"));
console.log(d[('x"' as any).anchor('v"&w')], d[s.link()], d[s.fontcolor(7)]);
let t: any = "x";
for (let i = 0; i < 2; i++) t = t.sub();
console.log(t, d[t]);
const conv: any[] = [{ toString() { return "abc"; } }, "q", 5, new String("abc")];
for (const r of conv) {
  const k = (String.prototype as any).sub.call(r);
  console.log(k, d[k], String.prototype.trim.call(r), String.prototype.normalize.call(r));
}
console.log(d[(new String("abc") as any).sub()]);
const mark = some(1) ? "\u0338" : "z";
console.log(d[("a>" + mark).normalize()], ("a>" + mark).normalize("NFD").length);
console.log(d[("ab  " + (some(1) ? " " : "z")).trim()], d["\ufeff ab\u2028\u00a0".trim()]);
console.log(d["toString".sub ? ("toString" as any).sub() : ""], d["valueOf".normalize()] === Object.prototype.valueOf);
console.log(JSON.stringify([" a ".trimStart(), " a ".trimEnd(), "\u0085a".trim().length]));
try {
  "a".normalize("x" as any);
} catch (e: any) {
  console.log(e.name);
}
