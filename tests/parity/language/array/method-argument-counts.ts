// A call with too few or too many arguments compiles, evaluates every
// argument and behaves as the method does without the extra ones.
const log: string[] = [];
const seen = (name: string, value: any) => (log.push(name), value);
const make = (): any[] => [1, 2, 3, 2, 1];
const numbers: number[] = [5, 6, 7];

console.log("copyWithin()", (make() as any).copyWithin());
console.log("copyWithin(4)", (make() as any).copyWithin(1, 2, 4, seen("copyWithin", 9)));
console.log("literal copyWithin()", ([1, 2, 3] as any).copyWithin());
console.log("number[] copyWithin()", (numbers as any).copyWithin());
console.log("fill()", (make() as any).fill());
console.log("fill(5)", (make() as any).fill(0, 1, 3, seen("fill a", 9), seen("fill b", 9)));
console.log("literal fill(4)", ([1, 2, 3] as any).fill(8, 1, 2, seen("fill c", 9)));
console.log("includes(3)", (make() as any).includes(3, 1, seen("includes", 9)));
console.log("indexOf(3)", (make() as any).indexOf(2, 2, seen("indexOf", 9)));
console.log("lastIndexOf(3)", (make() as any).lastIndexOf(2, 2, seen("lastIndexOf", 9)));
console.log("slice(3)", (make() as any).slice(1, 3, seen("slice", 9)));
console.log("reduce(3)", (make() as any).reduce((a: number, b: number) => a + b, 10, seen("reduce", 9)));
console.log("reduceRight(3)", (make() as any).reduceRight((a: string, b: number) => a + b, "", seen("reduceRight", 9)));
console.log("pop(2)", (make() as any).pop(seen("pop a", 1), seen("pop b", 2)));

class Holder {
  items: number[] = [1, 2, 3];
  last() {
    return (this.items as any).pop(seen("field pop", 1));
  }
}
console.log("field pop(1)", new Holder().last());
console.log(log.join(", "));

for (const name of ["reduce", "reduceRight"] as const) {
  try {
    (make() as any)[name]();
  } catch (error: any) {
    console.log(name, error.name, error.message);
  }
}
