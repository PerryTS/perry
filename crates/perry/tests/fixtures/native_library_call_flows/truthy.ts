import { rec } from "natx";

class Q { x = 1 }
const p = new Q();

// A test of a field of a native-born value: native code stored a truthy
// value there, a falsy one, or made the record without the key.
// `show` reads only what passed the test: a program object whose `flag`
// is its second slot, or the native record.
function show(o: any): string {
  return "truthy " + o.flag + " " + o.n + " " + typeof o;
}
function pick(o: any): string {
  if (o && o.flag) {
    return show(o);
  }
  return "falsy " + (o ? o.flag + " " + o.n : o);
}
console.log("present", pick(rec(1)));
console.log("absent", pick(rec(0)));
console.log("zero", pick(rec(2)));
console.log("program", pick({ n: 1, flag: 0 }), pick({ n: 2, flag: "s" }), pick(null), p.x);
// The same test decided against a Boolean constant.
function exact(o: any): string {
  if (o.flag === true) return "true";
  if (o.flag === false) return "false";
  return "other " + o.flag;
}
console.log("exact", exact(rec(1)), exact(rec(0)), exact({ flag: false }), exact({ flag: true }));
