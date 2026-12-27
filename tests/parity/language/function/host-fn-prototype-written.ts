// The `prototype` object of a host function, written through a descriptor, a
// composed key and code the compiler does not identify, is read back through
// the function that shares it.
import * as util from "node:util";

function test(p: any): number { return p ? 1 : 0; }

function fill(o: any, mark: string): void {
  o[Symbol.toPrimitive] = function () { return mark; };
  o[mark] = "yes";
}

const described: any = (Object.getOwnPropertyDescriptor(setTimeout, "prototype") as any).value;
fill(described, "described");
const composed: any = (setTimeout as any)["proto" + (process.argv[4] ?? "type")];
fill(composed, "composed");

const c: any = (util as any)[process.argv[3] ?? "callbackify"](async (f: any) => {
  fill(f.prototype, "handed");
  return 1;
});
c(setTimeout, () => {
  const o: any = (setTimeout as any).prototype;
  console.log(test(o[Symbol.toPrimitive]), `${o}`);
  console.log(test(o.described), test(o.composed), test(o.handed));
  console.log((setTimeout as any).prototype.handed);
});
