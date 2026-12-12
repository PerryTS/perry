// CLASSREALM: a Function.prototype patch before the class's first use is
// observed by the class, its methods and every other function.
(Function.prototype as any).tag = function (this: Function) {
  return "tag:" + this.name;
};
class K {
  static m(): number {
    return 2;
  }
}
console.log("static", K.m());
console.log("class tag", (K as any).tag());
console.log("method tag", (K.m as any).tag());
console.log("fn tag", (function named() {} as any).tag());
console.log("has", "tag" in K, Object.prototype.hasOwnProperty.call(K, "tag"));
