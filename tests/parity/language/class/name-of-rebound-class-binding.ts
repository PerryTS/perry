// An anonymous class takes the name of the variable it initializes, also when
// the variable is exported, declared in a loop head, or holds another value later.
class Other {}
const show = (label: string, value: any) => {
  let text = "";
  try { new value().fail(); } catch (e: any) { text = e.stack.split("\n")[1].trim().split(" (")[0]; }
  console.log(label, value.name, new value().constructor.name, text);
};
export let Let: any = class { fail() { throw new Error("x"); } }; show("let", Let); Let = Other;
export var Var: any = class { fail() { throw new Error("x"); } }; show("var", Var); Var = Other;
export const Const: any = class { fail() { throw new Error("x"); } }; show("const", Const);
export let Cast = (class extends Other { fail() { throw new Error("x"); } }) as any; show("cast", Cast); Cast = Other;
export let Static: any = class { static name = "own"; }; console.log(Static.name); Static = Other;
export let Self: any = class { static self = this.name; }; console.log(Self.self); Self = Other;
let plain = class { fail() { throw new Error("x"); } } as any; show("plain", plain); plain = Other;
for (let head: any = class { fail() { throw new Error("x"); } }, i = 0; i < 1; i++) { show("head", head); head = Other; }
console.log(Let.name, Var.name, Cast.name, Static.name, plain.name);
