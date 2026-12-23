// Constructors other modules extend: rest, arguments, defaults, returned objects.
export class R { n = 1; constructor(...r: any[]) { this.n = r.length; } }
export class R1 { a: any; n = 1; r: any[]; constructor(a: any, ...r: any[]) { this.a = a; this.n = r.length; this.r = r; } }
export class RArr { r: any[]; constructor(...r: any[]) { this.r = r; } first() { return this.r[0]; } }
export class Args { n = 1; f: any; constructor() { this.n = arguments.length; this.f = arguments[0]; } }
export class Args1 { a: any; n: number; constructor(a?: any) { this.a = a; this.n = arguments.length; } }
export class Def { a: any; b: any; constructor(a: any = 7, b: any = a + 1) { this.a = a; this.b = b; } }
export class Plain { a: any; b: any; constructor(a: any, b: any) { this.a = a; this.b = b; } }
export class Mid extends R { m = 2; constructor(...x: any[]) { super(0, ...x); } }
export class MidNo extends R { m = 2; }
export class Join { s = ""; constructor(...r: string[]) { this.s = r.join("+"); } }
export class Sum { t = 0; constructor(...r: number[]) { for (const x of r) this.t += x; } }
export class Des { x: any; y: any; constructor({ x, y }: any, [z]: any[] = [9]) { this.x = x; this.y = y ?? z; } }
export class Count { static made = 0; n = 0; constructor(...r: any[]) { this.n = r.length; Count.made += r.length; } }
export class Meth { n = 0; set(...r: any[]) { this.n = r.length; return this; } }
export default class Dflt { n = 1; constructor(...r: any[]) { this.n = r.length; } }
export const mix = (B: any) => class extends B { k = 1; constructor(...r: any[]) { super(...r, "mix"); } };
