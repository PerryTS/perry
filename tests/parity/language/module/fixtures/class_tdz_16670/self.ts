// Reads its own class through a namespace import of itself, and by
// instanceof with a left operand that prints.
import * as self from "./self.ts";
const left = () => {
  console.log("left operand");
  return {};
};
const reads: [string, () => unknown][] = [
  ["self namespace", () => typeof (self as any).S],
  ["local instanceof", () => left() instanceof S],
];
for (const [k, f] of reads) {
  try {
    console.log(k, f());
  } catch (e: any) {
    console.log(k, e.constructor.name + ": " + e.message);
  }
}
export class S {}
console.log("after", typeof (self as any).S, left() instanceof S);
// Its static block runs before the module binding is initialized.
export class T {
  static {
    try {
      console.log("static", typeof (self as any).T);
    } catch (e: any) {
      console.log("static", e.constructor.name + ": " + e.message);
    }
  }
}
