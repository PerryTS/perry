import { Parent } from "./parent.ts";
export class Child extends Parent { b = 2; #c = 3; c() { return this.#c; } }
export class Empty extends Parent { }
export class Deep extends Child { d = 4; }
