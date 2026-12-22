import { format } from "node:util";

// `%s` keeps the literal form of a bigint and of negative zero, and inspects a
// primitive wrapper unless the program gave it a `toString`.
console.log(format("%s %s %s", 1n, -5n, -0));
console.log(format("%s %s %s", 0, 1.5, NaN));
console.log(format("%s %s %s", new String("x"), new Number(3), new Boolean(true)));
class Shout extends String {
  toString() {
    return "loud";
  }
}
console.log(format("%s", new Shout("x")));
const own: any = new String("x");
own.toString = () => "own";
console.log(format("%s", own));
