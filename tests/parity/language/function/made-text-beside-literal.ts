// A literal and a text made at run time reach one switch and one key.
const one: any = "l", two: any = "ong";
const long: any = process.argv.length < 90;
function f(p: any): any { switch (p) { case "x": return "clause x"; case "long": return "clause long"; case "zz": return "clause zz"; default: return "none"; } }
const o: any = { x: "X", long: "L", other: "O" };
class T { f(k: any): any { return o[k]; } }
const t = new T();
console.log(f(long ? one + two : "x"), f(long ? "x" : one + two), f(one + two), f("zz"), f(one));
console.log(t.f(long ? one + two : "x"), t.f(long ? "x" : one + two), t.f(one + two), t.f("other"), t.f(one));
const v: any = t.f(one + two);
if (v === "L") console.log("arrived"); else console.log("lost");
