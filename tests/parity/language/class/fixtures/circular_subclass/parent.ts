import { Child, Empty, Deep } from "./child.ts";
export class Parent { a: any = 1; #p = 7; t: any; constructor(x: any = 0) { this.t = 5 + x; } p() { return this.#p; } make() { return new Child(); } }
export class Other { make(x: any) { return new (Child as any)(x); } empty(x: any) { return new (Empty as any)(x); } deep(x: any) { return new (Deep as any)(x); } }
export const arrow = () => new Child();
export function plain() { return new Child(); }
