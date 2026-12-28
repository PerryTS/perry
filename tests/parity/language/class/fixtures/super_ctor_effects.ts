// Parents that read new.target, return an object or forward to a native class.
export class NT { t: any; constructor(...r: any[]) { this.t = [new.target.name, r.length]; } }
export class NT0 { t: any; constructor(a: any) { this.t = new.target.name + a; } }
export const other = { tag: "other" } as any;
export class Ret { v = 1; constructor(a?: any) { if (a) return other; } }
export class Give { constructor(o: any) { return o; } }
export class RestDef { a: any; r: any; constructor(a: any = "d", ...r: any[]) { this.a = a; this.r = r; } }
export class ArgsRest { n: any; constructor(a: any, ...r: any[]) { this.n = [arguments.length, a, r]; } }
export class NoCtorBase extends RestDef {}
export class Fwd extends RestDef { f = 1; }
export class Many { r: any; constructor(a: any, b: any, c = 3, ...r: any[]) { this.r = [a, b, c, r]; } }
export class Err2 extends Error { extra: any; constructor(m: string, ...r: any[]) { super(m); this.extra = r; } }
export class Mp extends Map<any, any> { cnt: number; constructor(...r: any[]) { super(r); this.cnt = r.length; } }
export class Err3 extends TypeError { code = "E"; constructor(code: string, m: string) { super(m); this.code = code; } }
export class Err4 extends Err3 { more = 1; }
export class ErrPlain extends RangeError {}
