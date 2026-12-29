export class Root { r: any; constructor(x: any) { this.r = x; } who() { return this.constructor.name; } }
export class ReturnsOther { a = 1; constructor(o?: any) { if (o) return o; } }
export class UnderOther extends ReturnsOther { b = 2; #p = 7; constructor(o?: any) { super(o); } p() { return this.#p; } static has(o: any) { return #p in o; } }
export class ReturnsThis { a: any; constructor(x: any) { this.a = x; return this; } }
export class ReturnsPrim { a: any; constructor(x: any) { this.a = x; return 5 as any; } }
export class DerivedPrim extends Root { constructor(x: any) { super(x); return 5 as any; } }
export class Throws extends Root { constructor(x: any) { super(x); if (x < 0) throw new RangeError("neg"); } }
export class UnderThis extends ReturnsThis { #q = 3; b: any; constructor(x: any) { super(x); this.b = x; return this; } q() { return this.#q; } }
export class ReturnsProxy extends Root { #r = 4; constructor(x: any) { super(x); return new Proxy(this, {}) as any; } static has(o: any) { return #r in o; } }
export class ReturnsNull extends Root { constructor(x: any) { super(x); return null as any; } }
