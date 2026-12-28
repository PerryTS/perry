// Each evaluation of a class inherits the statics of its own parent.
function extend(P: any): any {
  class K extends P {}
  return K;
}
class First {
  static tag = "first";
  static name2(this: any) { return "First " + this.tag; }
}
class Second {
  static tag = "second";
  static name2(this: any) { return "Second " + this.tag; }
}
const X = extend(First), Y = extend(Second);
console.log(X.name2(), "|", Y.name2());
new Y();
console.log(X.name2(), "|", Y.name2());
new X();
const method = "name2";
console.log(X[method](), "|", Y[method]());
