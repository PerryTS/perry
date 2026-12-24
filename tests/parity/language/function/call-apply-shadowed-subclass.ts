// Function receivers whose `call` / `apply` is NOT Function.prototype's own:
// an own property, a subclass's member, a replaced [[Prototype]]. The member
// is read from the receiver (ECMA-262 10.1.8.1) and that value is called.
// One program per kind: a store in one would unprove the sites of the others.
function t(name: string, run: () => unknown): void {
  let out: string;
  try {
    out = String(run());
  } catch (e) {
    out = "threw " + (e as Error).name;
  }
  console.log(name, out);
}
const list = [1, 2, 3];

// A subclass: static members of its parent.
class Base {
  static call(x: number): string { return this.name + " static call " + x; }
  static apply(x: any, y: any): string { return this.name + " static apply " + y.length; }
}
class Sub extends Base {}
t("Sub.call", () => (Sub as any).call(1));
t("Sub.apply", () => (Sub as any).apply(1, list));
