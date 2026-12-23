import { child, own } from "./base_child.ts";
for (let i = 0; i < 2; i++) {
  try { console.log("b", child(i)); } catch (e: any) { console.log("b", e.name, e.message); }
  console.log("own", JSON.stringify(own(i)), own(i).hi());
}
export class Base { a: number; constructor(a: number) { this.a = a; } hi() { return "base" + this.a; } }
for (let i = 0; i < 2; i++) { const c = child(i); console.log("b2", JSON.stringify(c), c.hi(), c instanceof Base); }
