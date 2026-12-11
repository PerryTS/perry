// Regression tests: well-known-symbol methods on class *expressions*.
const D: any = class {
  name: string;
  constructor(name: string) { this.name = name; }
  [Symbol.dispose]() { console.log("disposed", this.name); }
};
{
  using d = new D("x");
  console.log("in scope");
}
console.log("after");
