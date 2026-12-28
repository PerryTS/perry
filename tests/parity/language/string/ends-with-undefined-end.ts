// An undefined end position of `endsWith` is the end of the string, on a
// receiver of any type and through every way to call the method.
const u: any = undefined;
for (const s of ["abc", "a string that is too long to be held in the value: abc"] as any[]) {
  console.log(s.endsWith("c", u), s.endsWith("c"), s.endsWith("b", u), s.endsWith("", u));
  console.log(s.endsWith("c", null), s.endsWith("", null), s.endsWith("c", NaN), s.endsWith("c", Infinity));
  console.log(s.endsWith("ab", s.length - 1), s.endsWith("ab", String(s.length - 1)), s.endsWith("c", {}));
  console.log(s.startsWith("a", u), s.includes("c", u), s.slice(1, u) === s.slice(1));
}
const typed: string = ["x", "yz"].join("");
console.log(typed.endsWith("z", undefined), typed.endsWith("z", u), typed.endsWith("y", u));
const endsWith: any = String.prototype.endsWith;
console.log(endsWith.call("abc", "c", u), endsWith.apply("abc", ["c", u]), endsWith.call(12, "2", u));
const boxed: any = new String("abc");
console.log(boxed.endsWith("c", u), boxed.endsWith("b", u));
