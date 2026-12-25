// String.prototype.split (ECMA-262 22.1.3.23) of constants, its pieces used
// as the keys of an ordinary dictionary.
const some = process.argv.length > 1;
const d: any = { a: 1, b: 2, c: 3, "": 4, "a|b": 5, "\u00e4": 6 };
function last(c: string): any {
  let r: any;
  for (const t of c.split("|")) r = t;
  return r;
}
for (const c of ["a|b", "c", "a|toString", "", "b|"]) {
  const k = last(c);
  console.log(JSON.stringify(k), typeof d[k], typeof d[k] === "number" ? d[k] : "-");
}
const sum = (xs: string[]): string => xs.map((x) => String(d[x])).join(",") + "/" + xs.length;
console.log(sum("abc".split("")), sum("".split("")), sum("".split("|")));
console.log(sum("a|b".split()), sum("a|b".split(undefined as any)));
console.log(sum("a|b|c".split("|", 2)), sum("a|b|c".split("|", 0)), sum("a|b|c".split("|", -1)));
console.log(sum("a||b".split("|")), sum("abab".split("ab")), sum("aaa".split("aa")));
console.log(sum("\u00e4|a".split("|")), sum("anullb".split(null as any)));
const own: any = { [Symbol.split](s: string, lim: any) { return [s, "c", lim === undefined ? "b" : "a"]; } };
console.log(sum("a".split(own)), sum("a".split(own, 1)));
const text: any = { toString() { return "|"; } };
console.log(sum("a|b".split(text)), sum("a|b".split(some ? "|" : (undefined as any))));
console.log(sum("a1b".split(1 as any)), sum((String.prototype as any).split.call({ toString: () => "a|c" }, "|")));
console.log(sum((new String("b|c") as any).split("|")), sum("a|b".split(/\|/)));
