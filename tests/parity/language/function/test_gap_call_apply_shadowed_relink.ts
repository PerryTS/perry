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

// The prototype relinked, by both operations, and to null.
function linked(): string { return "body"; }
t("linked.call before", () => linked.call(null as any));
Object.setPrototypeOf(linked, {
  call(this: any, x: number) { return (this === linked) + " proto call " + x; },
  apply(this: any, x: any, y: any) { return (this === linked) + " proto apply " + y.length; },
});
t("linked.call", () => linked.call(1 as any));
t("linked.apply", () => linked.apply(1 as any, list as any));
const relinked: any = function () { return "body"; };
relinked.__proto__ = { apply: Reflect.apply };
t("relinked.apply", () => relinked.apply((...a: any[]) => a.length, null, list));
t("relinked.call", () => relinked.call(1));
const bare: any = Object.setPrototypeOf(() => "body", null);
t("bare.call", () => bare.call(1));
t("bare.apply", () => bare.apply(1, list));
