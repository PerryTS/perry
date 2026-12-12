// CLASSREALM + DEC 250: a write reaching Function.prototype through a class's
// [[Prototype]] before anything reads a global is the program's write: the
// intrinsic born for the class value is sealed at birth.
class Q {
  static q(): number {
    return 5;
  }
}
const fp = (Q as any).__proto__;
let replaced = "ok";
try {
  fp.call = function () {
    return "patched";
  };
} catch (e) {
  replaced = (e as Error).message;
}
console.log("replace", replaced);
console.log("q", Q.q(), Q.q.call(null));
console.log("same", fp === Function.prototype, Function.prototype.call === fp.call);
