// `%s` inspects a Date, unless the program gave it a conversion to a string.
import util from "node:util";

const date = new Date(Date.UTC(2020, 1, 3, 4, 5, 6, 7));
console.log("%s", date);
console.log(util.format("%s|%s", date, new Date(NaN), date));
console.log(JSON.stringify(util.formatWithOptions({ colors: true }, "%s %O", date, date)));

class Named extends Date {
  toString() {
    return "class text";
  }
}
class Primitive extends Date {
  [Symbol.toPrimitive](hint: string): any {
    return "class primitive " + hint;
  }
}
class Plain extends Date {}
console.log("%s", new Named(0));
console.log("%s", new Primitive(0));
console.log(util.format("%s", new Plain(0)).endsWith("1970-01-01T00:00:00.000Z"));

const own: any = new Date(0);
own.toString = () => "own text";
console.log("%s", own);
const builtIn: any = new Date(0);
builtIn.toString = Object.prototype.toString;
console.log("%s", builtIn);
const primitive = Object.defineProperty(new Date(0), Symbol.toPrimitive, { value: () => "primitive" });
console.log("%s", primitive);
