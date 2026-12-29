// Classes with symbol-keyed fields before, between and after named ones.
const T = Symbol.toStringTag;
export class Mid { a = 1; [Symbol.toStringTag] = "Tag"; b: any = 2; }
export class Two { [Symbol.iterator] = 1; a = 1; [Symbol.toStringTag] = "Two"; b = 2; [Symbol.for("reg")] = 3; c = 4; }
export class Kid extends Mid { c = 3; [Symbol.hasInstance] = 4; d = 5; }
export class KidSame extends Mid { c = 3; [Symbol.toStringTag] = "Kid"; b = 9; }
export class Thrower { a = 1; [Symbol.toStringTag] = "Th"; x = this.boom(); b = 2; constructor(s: any) { s.never = 1; } boom(): any { (globalThis as any).__t = this; throw new Error("half " + Reflect.ownKeys(this).map(String).join()); } }
export class Early { log: any[] = [Reflect.ownKeys(this)]; [Symbol.toStringTag] = this.log.push(Reflect.ownKeys(this)); b = this.log.push(Reflect.ownKeys(this), (this as any).b, (this as any)[T]); }
export class SetTag { static calls: any[] = []; set [Symbol.toStringTag](v: any) { SetTag.calls.push(v); } get [Symbol.toStringTag]() { return "acc"; } }
export class Child extends SetTag { a = 1; [Symbol.toStringTag] = "own"; b = 2; }
const mk = (Symbol: any) => class Shad { a = 1; [Symbol.toStringTag] = "str"; b = 2; };
export const Shad = mk({ toStringTag: "plainkey" });
export class OwnShadow { a = 1; [String(Symbol.toStringTag)] = "x"; [Symbol.toStringTag] = "y"; b = 2; }
export class Frozen { a = 1; [Symbol.toStringTag] = "F"; b = 2; constructor() { Object.freeze(this); } }
const loc = Symbol("loc");
export class Loc { a = 1; [loc] = 1; b = 2; [Symbol.toStringTag] = "L"; c = 3; }
export class RegF { a = 1; [Symbol.for("k")] = 1; b = 2; [Symbol.for("Symbol.toStringTag")] = 5; }
export class Undef { a = 1; [Symbol.toStringTag]; b = 2; c; }
export class StrC { a = 1; ["k" + 1] = "dyn"; b = 2; [Symbol.toStringTag] = "S"; c = 3; }
let u: any = Date.now() > 0 ? Symbol.toPrimitive : "s";
export class Unknown { a = 1; [u] = 1; b = 2; }
