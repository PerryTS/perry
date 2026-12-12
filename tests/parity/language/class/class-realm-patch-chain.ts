// CLASSREALM: a write reaching Function.prototype through a class's
// [[Prototype]] before anything reads a global is the program's write.
class Q {
  static q(): number {
    return 5;
  }
}
const fp = Object.getPrototypeOf(Q);
fp.extra = 42;
(Q as any).__proto__.greet = function (this: Function) {
  return "hi " + this.name;
};
console.log("q", Q.q());
console.log("extra", (function () {} as any).extra, ((() => 0) as any).extra);
console.log("greet", (Q as any).greet(), (Q.q as any).greet());
console.log("same", fp === Function.prototype, Function.prototype.hasOwnProperty("extra"));
const origCall = Function.prototype.call;
(Q as any).__proto__.call = function (this: any, ...a: any[]) {
  return "patched";
};
console.log("call patched", (Q.q as any).call(null));
Function.prototype.call = origCall;
console.log("call restored", Q.q.call(null));
