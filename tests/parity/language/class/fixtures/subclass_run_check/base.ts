export class Base { a: any; b: any; constructor(x: any) { this.a = x; this.b = x; } }
export class Wide { k: any; constructor(x: any) { this.k = x; } }
// no declared fields: each store is a [[Set]], which a prototype can intercept
export class Open { constructor(x: any) { const t: any = this; t.a = x; t.b = x; } }
export class Bare { constructor(x: any) { (this as any).a = x; (this as any).b = x; } }
