import { Base } from "./base_parent.ts";
export function child(n: number) { class Child extends Base { b: number; constructor(n: number) { super(n); this.b = n; } } return new Child(n); }
export function local(B: any) { return class L extends B { l = 1; hi() { return "hi" + super.hi(); } } as any; }
export function own(n: number) { class Root { r: number; constructor(r: number) { this.r = r; } hi() { return "root" + this.r; } } return new (local(Root))(n); }
console.log("a", JSON.stringify(child(1)), child(2).hi(), child(1) instanceof Base);
