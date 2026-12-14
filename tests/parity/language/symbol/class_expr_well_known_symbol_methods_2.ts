// Regression tests: well-known-symbol methods on class *expressions*.
const P: any = class {
  [Symbol.toPrimitive](hint: string) { return hint === "number" ? 42 : "str"; }
};
console.log(+new P());
console.log(`${new P()}`);
