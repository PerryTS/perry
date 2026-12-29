import { Base, Wide, Bare, Open } from "./base.ts";
export class S1 extends Base { c: any; constructor(x: any) { super(x); this.c = x; } }
export class S2 extends Base { get sum() { return this.a + this.b; } d: any; constructor(x: any) { super(x); this.d = [x]; } }
export class S3 extends S1 { e: any; constructor(x: any) { super(x); this.e = "e" + x; } }
export class Setter extends Base { seen: any; set a2(v: any) { this.seen = v; } constructor(x: any) { super(x); (this as any).a2 = x; } }
export class W0 extends Wide { w0: any; constructor(x: any) { super(x); this.w0 = x + 0; } }
export class W1 extends Wide { w1: any; constructor(x: any) { super(x); this.w1 = x + 1; } }
export class W2 extends Wide { w2: any; constructor(x: any) { super(x); this.w2 = x + 2; } }
export class W3 extends Wide { w3: any; constructor(x: any) { super(x); this.w3 = x + 3; } }
export class W4 extends Wide { w4: any; constructor(x: any) { super(x); this.w4 = x + 4; } }
export class W5 extends Wide { w5: any; constructor(x: any) { super(x); this.w5 = x + 5; } }
export class W6 extends Wide { w6: any; constructor(x: any) { super(x); this.w6 = x + 6; } }
export class W7 extends Wide { w7: any; constructor(x: any) { super(x); this.w7 = x + 7; } }
export class W8 extends Wide { w8: any; constructor(x: any) { super(x); this.w8 = x + 8; } }
export class W9 extends Wide { w9: any; constructor(x: any) { super(x); this.w9 = x + 9; } }
export class W10 extends Wide { w10: any; constructor(x: any) { super(x); this.w10 = x + 10; } }
export class W11 extends Wide { w11: any; constructor(x: any) { super(x); this.w11 = x + 11; } }
export const wide = [W0, W1, W2, W3, W4, W5, W6, W7, W8, W9, W10, W11];
export class B1 extends Bare { constructor(x: any) { super(x); (this as any).c = x; } }
export class B2 extends B1 { constructor(x: any) { super(x); (this as any).d = x; } }
export class O1 extends Open { constructor(x: any) { super(x); (this as any).c = x; } }
