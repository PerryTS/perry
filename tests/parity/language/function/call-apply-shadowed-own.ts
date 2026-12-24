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

// Own properties on the function.
function own(): string { return "body"; }
(own as any).call = function (this: any, x: number) { return (this === own) + " own call " + x; };
(own as any).apply = function (this: any, x: any, y: any) { return (this === own) + " own apply " + y.length; };
t("own.call", () => own.call(1 as any));
t("own.apply", () => own.apply(1 as any, list as any));
function defined(): string { return "body"; }
Object.defineProperty(defined, "call", { get() { return () => "getter call"; } });
Object.defineProperty(defined, "apply", { value: Reflect.apply });
t("defined.call", () => defined.call(null as any));
t("defined.apply", () => (defined as any).apply((...a: any[]) => a.length, null, list));
