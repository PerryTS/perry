// Constructors that classes without one of their own reach in another module.
export class Rest { a: any; n = 1; constructor(...r: any[]) { this.a = r; this.n = r.length; } }
export class Fields { a = 1; b = 2; }
export class Args { a = 1; n: any; constructor(p?: any) { this.n = arguments.length; } }
export class Mixed { v: any; constructor(p: any, q: any = "d", ...r: any[]) { this.v = [p, q, r]; } }
export class Both { v: any; constructor(p: any, ...r: any[]) { this.v = [p, r, arguments.length]; } }
export class Plain { v: any; w = 9; constructor(p: any, q: any = 7) { this.v = [p, q]; } }
export class Private { #x = 4; get y() { return this.#x; } set y(v: any) { this.#x = v; } constructor(...r: any[]) { if (r.length) this.#x = r.length; } }
export class Target { t: any; constructor(...r: any[]) { this.t = new.target.name + r.length; } }
export class Failure extends Error { extra: any; constructor(m: string, ...r: any[]) { super(m); this.extra = r; } }
export const other: any = { tag: "other" };
export class Returns { v = 1; constructor(a?: any) { if (a) return other; } }
export class Empty {}
