const __e = /q/;
__e.test("z");
function B(this: any): any {
  return /a/;
}
class X extends (B as any) {}
function F() {}
F.prototype = new X();
class Y extends (F as any) {
  source = "\\p{L}";
  flags = "u";
}
console.log("aéb1".split(new Y() as any));
