// CLASSREALM + DEC 250: a Function.prototype write before the class's first
// use meets the sealed intrinsic; the class then links to that same object.
let outcome = "ok";
try {
  Function.prototype.toString = function (this: Function) {
    return "patched";
  };
} catch (e) {
  outcome = (e as Error).message;
}
console.log("patch", outcome);
class K {
  static m(): number {
    return 2;
  }
}
console.log("static", K.m());
console.log("same toString", K.toString === Function.prototype.toString);
console.log("proto", Object.getPrototypeOf(K) === Function.prototype);
